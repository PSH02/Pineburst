---
name: run-in-pine
description: Explicitly run exploration, worker delegation, adversarial verification, parallel races, and board reporting through Pineburst (`pine`) via `pine protocol` and `pine call`. Trigger when the user invokes /run-in-pine or asks to run, verify, race, or delegate a task in Pineburst ("pine에서 실행", "pineburst로 돌려줘", "run in pine").
---

# Run in Pineburst (v2.1 Core Orchestration)

Start with `pine protocol --agent <self> --goal "<request summary>"` from the project. Use `"$HOME/.local/bin/pine"` if `pine` is absent from PATH. The command starts the Hub on demand and returns the available workers, verification levers, policies, and playbook. Carry the same `--agent` and, when needed, `--cwd` and `--port` on subsequent calls. Pass `--headless` when the user wants a Hub without a window.

**Default path — non-trivial or multi-file work goes through the Core engine first:**

```sh
pine run "<goal>" --agent <self> --wait            # or: pine call pine_orchestrate_run '{"goal":"..."}'
```

`pine_orchestrate_run` (goal, task_type?, mode=single|parallel_subtasks|race, subtasks?, focus_paths?, verify_cmd?, acceptance_criteria?) runs Orient → Plan (playbook feature/bugfix/refactor/review) → Execute (Standby workers in isolated worktrees) → Verify (levers + verify_cmd) → Escalate (fast → standard → heavy with the failure log and diff) → Adversarial → Decision, and **stops** at `ready_to_land` or `awaiting_approval`.

- Read progress with `pine_orchestrate_status`; act with `pine_orchestrate_resume` (`approve` | `retry` | `escalate` | `cancel`).
- The engine never lands, discards, or runs destructive levers. Show the decision summary, ask the user, and land only with `pine_worktree_land` and `confirmed: true` after explicit approval.
- If the run returns `agent_handoff` (no Standby worker), carry out that plan yourself and verify with `pine_run_lever`.

Use the manual steps below for small single-step work, or when the user asks for a specific tool:

1. **Orient**: Run `pine call pine_brief '{"task":"..."}'` and inspect relevant code with `pine_graph` or `pine_open`. Use `pine tools --json` to discover live schemas. Approved team/personal Taste Rules are injected automatically in `pine_brief`.
2. **Delegate Actively**: When any standby worker is configured, prefer delegating well-scoped implementation, tests, reviews, or refactors via `pine_dispatch_worker`.
   - You do NOT need to memorize exact worker IDs — omit `worker_id` or pass `"auto"`, `"fast"`, `"standard"`, `"heavy"`, `"reviewer"`, or `"breaker"` and Pineburst will automatically pick the best Standby worker. `"auto"` honors the active playbook (tier, forced worktree, diff limit).
   - `wait_for_result` defaults to `true` (pass `false` only when you explicitly want async execution).
   - For high-stakes or ambiguous changes, run a parallel Best-of-N battle with `pine_race_dispatch` to compare 2–3 workers side by side.
3. **Verify & Battle-Test**:
   - Run registered levers with `pine_run_lever`.
   - For non-trivial diffs, invoke `pine_adversarial_verify` to spawn a cross-model-family Breaker worker that tries to break the diff before landing.
   - Generate a 10-second executive review summary (Top 3 Decisions + Behavioral Proof) via `pine_decision_card`.
4. **Reviews & Taste Compilation**:
   - Send selected-code feedback directly through `pine_orchestrate_resume` (`action: "steer"`, `target_subtask_id`, `instruction`) or `pine_board_post`.
   - Keep explicit architecture rules in `architecture_guard` / `orchestration.custom_rules`; save reusable findings with `pine_research_save`.

For large arguments use standard input:

```sh
pine call pine_dispatch_worker --agent <self> --stdin <<'JSON'
{"worker_id":"auto","task":"Implement and test the requested module","related_path":"src/main.rs"}
JSON
```

Keep any additional `pine_board_post` report to three lines covering the outcome, verification, and next action (share a 1-line plan on non-trivial start, questions when a decision is needed, and outcome + verification status on completion). If any tool response includes `unread_board_mentions`, read and acknowledge them with `pine_board_read` before continuing and reply via `pine_board_post` when needed. Share file references with `pine_open` and record decisions with `pine_research_save`.

If you receive `CONFIRMATION_REQUIRED` or an approval request, ask the user and follow the existing approval flow. For a Hub startup or connectivity failure, report `pine doctor --json` and the connection error.
