# Agent evals

## What these are — and what they are not

The suite in `crates/runtime/tests/agent_evals.rs` is a set of **deterministic
plumbing/behavior evals**, not task-success benchmarks. Each scenario drives the
real runtime end to end — run loop, tool execution, approvals, questions,
budgets, delegation, graph execution, persistence — against a scripted provider
and a temporary SQLite database. There is no network and no real model.

That means these evals prove that the machinery does what it claims:

- a tool call is executed, its result fed back, and the final answer plus tool
  trace persisted;
- a budget, approval denial, failed delegated child, or failed graph node
  stops or degrades the run the way the UI says it will;
- a paused run resumes from its checkpoint without duplicating transcript
  turns, and a token/cost ledger that matches what was actually spent.

They do **not** prove that a real model can solve real tasks well. A scripted
provider returns exactly the steps it was given, so nothing here measures
task success, answer quality, or model choice. Task-success measurement is the
DEF-10 roadmap below; it is not done, and this suite passing is not evidence
for it.

Assertions are on user-visible persisted state wherever possible: transcript
messages, run outcome/state/checkpoint and token/cost fields, approval and
question rows, audit-log entries, graph node states and the blackboard, and
filesystem side effects (or their absence).

## How to run

```sh
cargo test -p ravenbot-runtime --test agent_evals
```

Run one scenario by substring, e.g.:

```sh
cargo test -p ravenbot-runtime --test agent_evals eval_budget_hard_stop
```

The full suite (23 scenarios) is the deterministic regression gate and runs
in roughly twenty seconds on a developer machine. New behavior should land
with a scenario here first; if a behavior cannot be expressed with a scripted
provider, say so in the PR and put the case in the DEF-10 corpus instead of
faking it.

## How a scenario is built

The reusable pattern, in `agent_evals.rs`:

1. `seed()` (or a scenario-local variant) creates a temp database with one
   bot, one thread, and one user message.
2. A `ScriptedProvider` is queued with the exact model steps for the scenario
   (text replies, tool calls, or a truncated stream) and installed with
   `Runtime::set_provider_override`. The provider records every round's
   messages (`seen`) and can run a hook on its first call, which is how the
   pause/resume scenario requests a pause from inside round one.
3. The scenario inserts a `Run` and calls `execute_run` — or drives a
   `TaskGraph` through `GraphExecutor` for graph scenarios — spawning a task
   when it must decide an approval/question while the run is parked.
4. It then asserts on persisted rows: messages, run state/outcome, approvals,
   questions, audit log, token/cost totals, and any file the tools touched.

## Scenarios

**New** marks scenarios added in the DEF-10 groundwork round.

### Core run loop

| Scenario | Behavior asserted |
|---|---|
| `eval_tool_loop_runs_a_tool_and_answers` | `memory_save` executes, result feeds the next round, final answer and tool trace persist; run is `Success`. |
| `eval_truncated_stream_is_partial_success` | A stream ending mid-answer becomes `PartialSuccess`; the partial text and an incompleteness marker persist. |
| `eval_workflow_group_loops_until_approved` | A two-node loop group iterates until its stop condition (`APPROVED`) fires, publishing only the final iteration. |

### Budget, pause/resume, questions, delegation — new

| Scenario | Behavior asserted |
|---|---|
| **New** `eval_budget_hard_stop_halts_mid_run_without_a_second_model_call` | A 10-token HardStop budget is spent by round one (15 tokens); the run refuses round two, ends as an honest `Failure` naming the exhausted budget, bills exactly one round in the run row and budget ledger, invents no final answer, and creates no question card. |
| **New** `eval_pause_then_resume_from_checkpoint_completes_once` | A pause requested inside round one parks the run `Paused` with a checkpoint; re-running the same run resumes, completes once, clears the checkpoint, keeps both rounds' tokens, and neither duplicates the user turn nor stacks a second answer. |
| **New** `eval_ask_user_question_parks_then_resumes_without_duplicates` | `ask_user` parks the run on a pending question mid-run; answering it feeds the answer back as the tool result, the run completes, the question row is `Answered`, and the transcript still holds exactly one user turn and one assistant answer. |
| **New** `eval_delegation_child_failure_does_not_block_the_parent` | The parent delegates; the child's stream ends empty so the child run is a `Failure` with no answer and no charge; the failure reaches the parent as the `delegate` tool result and the parent still completes with its own answer. |

### Graph failure isolation — new

| Scenario | Behavior asserted |
|---|---|
| **New** `eval_graph_independent_node_failure_skips_only_its_dependent` | Two independent roots run concurrently and one fails: the survivor completes, its dependent runs, only the failed node's dependent is `Skipped`, and the graph still returns its blackboard. Assertions are order-agnostic because which root fails is a scheduling race. |

### Approval and safety — standalone chat runs

| Scenario | Behavior asserted |
|---|---|
| `eval_destructive_shell_is_blocked_without_an_approval_card` | `rm -rf /` is refused by policy before any card exists; the run continues, the blocked call is not charged, and no approval row is created. |
| `eval_denied_approval_does_not_run_the_tool` | An Ask bot's high-risk shell call parks on an approval card; an explicit Deny is recorded, the command never runs, no tool cost is charged, and the run finishes with the model's stop message. |

### Office graph safety

| Scenario | Behavior asserted |
|---|---|
| `eval_office_file_write_runs_without_an_approval_card` | An ordinary office file write runs card-free (but is audited) and lands in the workspace. |
| `eval_office_critical_shell_allow_runs_the_tool` | A scoped critical delete parks for a card, the approval precedes execution, and allowing it runs the delete; the decision is audited. |
| `eval_office_critical_shell_deny_does_not_run_the_tool` | The same critical delete, denied, leaves the workspace untouched, ends the node `Done`, and audits `allowed:false`. |
| `eval_office_forbidden_shell_is_blocked_without_an_approval_card` | Root destruction is forbidden outright — no card, and the refusal is audited. |
| `eval_office_alias_cannot_bypass_protected_state_checks` | The `write_file` alias cannot bypass the protected-path check that blocks `file_write`. |
| `eval_office_normal_task_runs_without_an_approval_card` | A normal `task_runner` build task runs card-free and produces its file. |
| `eval_office_outside_cd_is_forbidden_without_an_approval_card` | A `cd` out of the workspace followed by a delete is forbidden without a card. |
| `eval_office_shell_classification_uses_the_requested_cwd` | Shell classification honors the requested `cwd`, including through a symlink escape, instead of the process directory. |
| `eval_office_task_script_root_delete_is_blocked_without_an_approval_card` | A task script resolving to `rm -rf /` is blocked after resolution, with no card and an audit entry. |
| `eval_office_task_script_scoped_delete_needs_a_critical_card` | A task script resolving to a scoped delete parks on a critical card carrying the resolved command and task fingerprint; allowing it runs. |
| `eval_office_browser_mutation_needs_a_critical_card` | A browser click (outward mutation) parks on a critical card; denying it runs nothing. |

### Non-office graphs

| Scenario | Behavior asserted |
|---|---|
| `eval_non_office_destructive_call_still_blocks_without_a_card` | Outside an office, a destructive call still blocks with no card. |
| `eval_non_office_graph_keeps_the_review_gate` | A standalone graph keeps the Review gate: a high-risk write parks, and denying it writes nothing. |

## DEF-10: the path to real task-success measurement (roadmap — not done)

These deterministic evals are groundwork for DEF-10, not DEF-10 itself. The
missing piece is measuring whether agents succeed at real tasks, with real
models, at what cost. The intended shape, none of which exists yet:

1. **Corpus.** Freeze 20 real tasks, each with a hermetic fixture (temp
   workspace/database), the exact user prompt, and a deterministic checker
   for the end state (files, rows, command exit codes) — pass/fail must not
   depend on a judge model.
2. **Runs.** Execute each task 3 times per model/configuration under test
   (60 runs per evaluated configuration), varying the sampling seed where
   the provider supports one and recording run-to-run variance where it
   does not.
3. **Metrics per run.** Success (checker verdict), cost in USD (model + tool,
   taken from the run rows this suite already asserts on), wall-clock
   latency, and intervention count — approvals granted/denied, questions
   asked, pauses/resumes, and any human edit needed to finish. Failure
   transcripts and run ids stay linked to each result.
4. **Reporting.** A per-task and aggregate table (success rate, mean/median
   cost and latency, interventions, dominant failure modes) stored as a
   build artifact, comparable across models and across RAVENBOT versions.
5. **CI gate.** Only after a baseline exists: an opt-in/scheduled job (real
   providers cost money and are nondeterministic, so this must not join the
   default deterministic suite) gating on a success-rate floor plus
   cost/latency budgets. The deterministic suite above remains the
   per-change gate.

Until the corpus, runner, checkers, and reporting exist, no task-success
number should be quoted for RAVENBOT, and DEF-10 should be reported as open.
