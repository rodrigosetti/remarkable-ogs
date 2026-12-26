SHELL := /bin/bash
.DEFAULT_GOAL := doctor
.PHONY: doctor bootstrap build dev live emulator example linux-smoke test test-release-eligibility test-release-draft profile screenshots package-rm2 package-rm2-release
.PHONY: acceptance acceptance-correspondence acceptance-tap-to-play acceptance-beta acceptance-board acceptance-library acceptance-offline acceptance-remote katago

.PHONY: quality-tools quality
quality-tools:
	uv venv --allow-existing --python 3.12 .work/quality
	uv pip sync --strict --python .work/quality/bin/python scripts/quality-requirements.txt

quality:
	@bash scripts/quality.sh

doctor:
	@bash scripts/doctor.sh
bootstrap:
	@bash scripts/bootstrap.sh
build:
	cargo build --locked -p goban-app

dev live: build
	@set -e; if [[ '$@' = live && -f .env ]]; then set -a; source .env; set +a; fi; bash scripts/host.sh $@

katago:
	@python3 scripts/katago.py

emulator: build
	@bash scripts/emulator.sh
example:
	@bash scripts/emulator.sh example
linux-smoke: bootstrap
	@bash scripts/linux-example.sh example
	@bash scripts/linux-example.sh goban

test-release-eligibility:
	python3 tests/release_eligibility.py

test-release-draft:
	python3 tests/release_draft.py

test: build
	cargo test --locked --workspace
	@source scripts/qt.sh; QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software "$$qtbin/qmltestrunner" -input tests/qml
	@bash scripts/host.sh probe
	@bash scripts/host.sh signin

.PHONY: acceptance-result-save acceptance-library-lifecycle
acceptance acceptance-correspondence acceptance-tap-to-play acceptance-beta acceptance-result-save acceptance-library-lifecycle:
	@command -v uv >/dev/null || { echo 'Install uv first'; exit 1; }
	@[[ $@ = acceptance-correspondence ]] || command -v gnugo >/dev/null || { echo 'Install gnugo first'; exit 1; }
	cargo build --locked -p goban-app --features acceptance
	@bash scripts/host.sh $@

acceptance-board:
	@bash scripts/host.sh board-acceptance

acceptance-library: build
	@bash scripts/host.sh library-acceptance

acceptance-offline: build
	@command -v gnugo >/dev/null || { echo 'Install gnugo first'; exit 1; }
	@bash scripts/host.sh offline-acceptance

acceptance-remote: build
	@command -v gnugo >/dev/null || { echo 'Install gnugo first'; exit 1; }
	@bash scripts/host.sh remote-acceptance

screenshots: build
	@bash scripts/host.sh probe
profile:
	@[[ $$(uname -s) = Darwin ]] || { echo 'Profiling requires macOS' >&2; exit 1; }
	@$(MAKE) screenshots
	@bash scripts/host.sh profile
package-rm2:
	@bash scripts/package.sh
package-rm2-release:
	@bash scripts/package.sh --release
