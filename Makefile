ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
CUTEC := $(ROOT)/target/release/cutec

.PHONY: build test lint examples bindings check-bindings verify clean

build: $(CUTEC)

$(CUTEC): $(ROOT)/Cargo.toml $(wildcard $(ROOT)/crates/*/src/*.rs)
	cd $(ROOT) && cargo build --release

test: build
	cd $(ROOT) && cargo test --release
	$(ROOT)/scripts/test.sh
	python3 $(ROOT)/scripts/test_lsp.py

lint:
	cd $(ROOT) && cargo fmt --check
	cd $(ROOT) && cargo clippy --release -- -D warnings

examples: build
	$(ROOT)/scripts/run_examples.sh

# Regenerate the Qt bindings from the installed Qt 6 headers (needs libclang).
bindings: build
	$(ROOT)/target/release/cute-bindgen --out-dir $(ROOT)/bindings/qt6 --overrides $(ROOT)/bindings/qt6/overrides

check-bindings: build
	$(ROOT)/scripts/check_bindings.sh

verify: test check-bindings examples

clean:
	cd $(ROOT) && cargo clean
	rm -rf $(ROOT)/build
