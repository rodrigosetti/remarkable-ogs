# Goban

- Start with [.notes/HANDOFF.md](.notes/HANDOFF.md) for the current milestone, OGS beta account mapping, moderator thread, test evidence and open questions. Update it when approvals, verification or next steps change. Keep session-specific context there, not in source comments.
- Read [OGS_MVP_HANDOFF.md](OGS_MVP_HANDOFF.md) for the original brief and [README.md](README.md) for setup, supported terms and reproducible commands. Keep work local unless asked otherwise.
- Never automate play on human or production accounts. `make acceptance` is loopback self-play; `make acceptance-beta` reads a finished public game and replays it locally. Neither is permission to play on beta. Check the moderator decision and bot identities before any live automation.
- `.notes/` is tracked. Keep credentials in 1Password, never in notes, Git, logs, screenshots or fixtures. Do not display `.env` or token files. Do not install on the tablet or change firmware without explicit permission.
