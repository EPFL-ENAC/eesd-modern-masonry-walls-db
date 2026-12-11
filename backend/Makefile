BACKEND_PORT ?= 8000

.PHONY: help install dev test lint

help:                   ## Show available targets
	@grep -E '^[a-zA-Z_%-]+:.*?## .*$$' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "\033[36m%-20s\033[0m %s\n", $$1, $$2}'

install:                ## cargo fetch
	cargo fetch --locked

dev:                    ## the service on BACKEND_PORT (default 8000), settings from the environment
	cargo run --locked -- $(BACKEND_PORT)

test:                   ## cargo test
	cargo test --locked

lint:                   ## rustfmt (check) + clippy
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
