ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
CUTEC := $(ROOT)/target/release/cutec

.PHONY: build test lint examples verify clean

build: $(CUTEC)

$(CUTEC): $(ROOT)/Cargo.toml $(wildcard $(ROOT)/crates/cutec/src/*.rs)
	cd $(ROOT) && cargo build --release

test: build
	cd $(ROOT) && cargo test --release
	$(ROOT)/scripts/test.sh

lint:
	cd $(ROOT) && cargo fmt --check
	cd $(ROOT) && cargo clippy --release -- -D warnings

examples: build
	$(ROOT)/scripts/run_examples.sh

verify: test examples

clean:
	cd $(ROOT) && cargo clean
	rm -rf $(ROOT)/build/examples
