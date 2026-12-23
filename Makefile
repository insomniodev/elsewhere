# The entry point for the project's scripts and procedures; `make` lists them.
#
# scripts/sandbox.sh is the exception: it takes arguments on every call, and
# agents have to call it directly (see AGENTS.md).

.DEFAULT_GOAL := help
# Recipes share cargo's build lock, so running them in parallel gains nothing.
.NOTPARALLEL:
.PHONY: help setup doctor run fmt check licenses data-cities data-land data-zones

help: ## list the targets
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "  %-12s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

setup: ## prepare this machine: packages, toolchain, dependencies, a first run
	scripts/setup.sh

doctor: ## report whether this machine is ready; changes nothing
	scripts/setup.sh --check

run: ## run the app
	cargo run

fmt: ## format the code
	cargo fmt

# Keep in step with .github/workflows/ci.yml.
check: ## what CI checks: formatting, lints, tests
	cargo fmt --check
	cargo clippy --all-targets --all-features -- -D warnings
	cargo test

licenses: ## check every dependency's license is accepted (needs cargo-about)
	@mkdir -p target
	cargo about generate about.hbs -o target/dependency_licenses.md

# After any of these, update the hashes in data/manifest.toml.
data-cities: ## regenerate data/cities.tsv from GeoNames
	scripts/fetch-geonames.sh
	cargo run --features gen --bin geonames_gen

data-land: ## regenerate data/land.tsv from Natural Earth
	scripts/fetch-naturalearth.sh
	cargo run --features gen --bin land_gen

data-zones: ## regenerate data/zones.tsv from timezone-boundary-builder
	scripts/fetch-timezones.sh
	cargo run --features gen --bin zones_gen
