# Goban

- Read [README.md](README.md) for setup, supported terms and reproducible commands. Keep work local unless asked otherwise.
- If present, use `.notes/HANDOFF.md` for local test evidence, account mappings and approvals. Update it when approvals, verification or next steps change. Keep session-specific context out of source comments and Git.
- Never automate play on human or production accounts. `make acceptance` is loopback self-play; `make acceptance-beta` reads a finished public game and replays it locally. Neither is permission to play on beta. Check the moderator decision and bot identities before any live automation.
- This repository is public. Keep `.notes/` local and credentials in 1Password, never in notes, Git, logs, screenshots or fixtures. Do not display `.env` or token files. Do not install on the tablet or change firmware without explicit permission.
