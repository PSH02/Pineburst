---
name: run-in-pine
description: Explicitly run exploration, worker delegation, adversarial verification, parallel races, and board reporting through Pineburst (`pine`) via `pine protocol` and `pine call`. Trigger when the user invokes /run-in-pine or asks to run, verify, race, or delegate a task in Pineburst ("pine에서 실행", "pineburst로 돌려줘", "run in pine").
---

# Run in Pineburst (v2.0 Project Seatbelt)

Start with `pine protocol --agent <self> --goal "<request summary>"` from the project. Use `"$HOME/.local/bin/pine"` if `pine` is absent from PATH. The command starts the Hub on demand and returns the available workers, verification levers, policies, and playbook. Carry the same `--agent` and, when needed, `--cwd` and `--port` on subsequent calls. Pass `--headless` when the user wants a Hub without a window.

1. **Orient**: Run `pine call pine_brief '{"task":"..."}'` and inspect relevant code with `pine_graph` or `pine_open`. Use `pine tools --json` to discover live schemas. Approved team/personal Taste Rules are injected automatically in `pine_brief`.
2. **Delegate Actively**: When any standby worker is configured, prefer delegating well-scoped implementation, tests, reviews, or refactors via `pine_dispatch_worker`.
   - You do NOT need to memorize exact worker IDs — omit `worker_id` or pass `"auto"`, `"fast"`, `"standard"`, `"heavy"`, `"reviewer"`, or `"breaker"` and Pineburst will automatically pick the best Standby worker.
   - `wait_for_result` defaults to `true` (pass `false` only when you explicitly want async execution).
   - For high-stakes or ambiguous changes, run a parallel Best-of-N battle with `pine_race_dispatch` to compare 2–3 workers side by side.
3. **Verify & Battle-Test**:
   - Run registered levers with `pine_run_lever`.
   - For non-trivial diffs, invoke `pine_adversarial_verify` to spawn a cross-model-family Breaker worker that tries to break the diff before landing.
   - Generate a 10-second executive review summary (Top 3 Decisions + Behavioral Proof) via `pine_decision_card`.
4. **Reviews & Taste Compilation**:
   - Pull open comments with `pine_review_pull` and resolve them with `pine_review_resolve`.
   - Periodically compile recurring preferences from reviews, edits, and race selections via `pine_taste_compile`.

For large arguments use standard input:

```sh
pine call pine_dispatch_worker --agent <self> --stdin <<'JSON'
{"worker_id":"auto","task":"Implement and test the requested module","related_path":"src/main.rs"}
JSON
```

Keep any additional `pine_board_post` report to three lines covering the outcome, verification, and next action. Share file references with `pine_open` and record decisions with `pine_research_save`.

If you receive `CONFIRMATION_REQUIRED` or an approval request, ask the user and follow the existing approval flow. For a Hub startup or connectivity failure, report `pine doctor --json` and the connection error.
