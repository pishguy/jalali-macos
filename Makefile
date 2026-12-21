APP := dist/Jalali Calendar.app

.PHONY: build test run bundle open clean

build:
	cargo build

test:
	cargo test

run:
	cargo run

bundle:
	./scripts/bundle.sh

open: bundle
	open "$(APP)"

clean:
	cargo clean
	rm -rf dist
