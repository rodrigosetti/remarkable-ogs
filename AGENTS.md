# Goban

- Read [README.md](README.md) for setup, supported terms and reproducible commands. Keep work local unless asked otherwise.
- Track every task in `trk` and execute it through `trk`. Do not start work outside a `trk` run.
- Keep the primary checkout clean. Edit, test and commit repository changes only in the worktree assigned by `trk`. Before closing an issue or reporting completion, run `git status --porcelain` in the primary checkout and require empty output. If you find unrelated changes, report them; never stash, discard or commit someone else's work to make the check pass.
- If present, use `.notes/HANDOFF.md` for local test evidence, account mappings and approvals. Update it when approvals, verification or next steps change. Keep session-specific context out of source comments and Git.
- Never automate play on human or production accounts. `make acceptance` is loopback self-play; `make acceptance-beta` reads a finished public game and replays it locally. Neither is permission to play on beta. Check the moderator decision and bot identities before any live automation.
- This repository is public. Keep `.notes/` local and credentials in 1Password, never in notes, Git, logs, screenshots or fixtures. Do not display `.env` or token files. Do not install on the tablet or change firmware without explicit permission.
