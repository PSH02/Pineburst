---
name: run-in-pine
description: Explicitly run exploration, worker delegation, verification, and board reporting through Pineburst (`pine`) on demand via `pine protocol` and `pine call`. Trigger ONLY when the user invokes /run-in-pine or asks to run or delegate a task in Pineburst ("pine에서 실행", "pineburst로 돌려줘", "run in pine").
---

# Run in Pineburst

Start with `pine protocol --agent <self> --goal "<request summary>"` from the project. Use `"$HOME/.local/bin/pine"` if `pine` is absent from PATH. The command starts the Hub on demand and returns the available workers, verification levers, policies, and playbook. Carry the same `--agent` and, when needed, `--cwd` and `--port` on subsequent calls. Pass `--headless` when the user wants a Hub without a window.

1. Explore with `pine call pine_brief '{"task":"..."}'` and inspect relevant code with `pine_branch` or `pine_open`. Use `pine tools --json` to discover live schemas.
2. Implement directly when appropriate or call `pine_dispatch_worker` with the selected worker, task, related file, and `wait_for_result: true`. The worker lifecycle handles the file claim, release, and Board card.
3. Verify with `pine_run_lever` using the widget and button IDs from the protocol.
4. Pull relevant open comments with `pine_review_pull`. Apply feedback in the main coding session and pass completed review IDs and a short resolution to `pine_review_resolve`.

For large arguments use standard input:

```sh
pine call pine_dispatch_worker --agent <self> --stdin <<'JSON'
{"worker_id":"codex-reviewer","task":"Review the proposed changes","wait_for_result":true}
JSON
```

Keep any additional `pine_board_post` report to three lines covering the outcome, verification, and next action. Share file references with `pine_open` and record decisions with `pine_research_save`.

If you receive `CONFIRMATION_REQUIRED` or an approval request, ask the user and follow the existing approval flow. For a Hub startup or connectivity failure, report `pine doctor --json` and the connection error.
