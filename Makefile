ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST))))
CUTEC := $(ROOT)/target/release/cutec

PORT ?= 8000

.PHONY: site site-check site-serve background leaks build test test-install lint examples testing bindings check-bindings variants docs-test verify clean install uninstall

PREFIX ?= /usr/local
DESTDIR ?=

build: $(CUTEC)

$(CUTEC): $(ROOT)/Cargo.toml $(shell find $(ROOT)/crates -name "*.rs" -o -name Cargo.toml)
	cd $(ROOT) && cargo build --release

# Copies cutec, the runtime, the bindings and the CMake package to
# $(DESTDIR)$(PREFIX). It does not build: run `make build` first.
install:
	$(ROOT)/scripts/install.sh install "$(ROOT)" "$(DESTDIR)$(PREFIX)"

# Removes the files that `make install` put there, as the manifest lists them.
uninstall:
	$(ROOT)/scripts/install.sh uninstall "$(DESTDIR)$(PREFIX)"

# Installs to a folder under build/ and builds two apps against that copy only.
test-install: build
	$(ROOT)/scripts/test_install.sh

test: build
	cd $(ROOT) && cargo test --release
	$(ROOT)/scripts/test.sh
	python3 $(ROOT)/scripts/test_lsp.py

# The runtime of `background` from C++, also under ThreadSanitizer.
background: build
	$(ROOT)/scripts/test_background.sh

lint:
	cd $(ROOT) && cargo fmt --check
	cd $(ROOT) && cargo clippy --release -- -D warnings

examples: build
	$(ROOT)/scripts/run_examples.sh
	$(ROOT)/scripts/test_debug.sh

# Programs under AddressSanitizer with the leak check on.
leaks: build
	$(ROOT)/scripts/test_leaks.sh

# `cute_add_test` end to end, with tests that are meant to fail.
testing: build
	$(ROOT)/scripts/test_testing.sh
	$(ROOT)/scripts/test_modules_build.sh
	$(ROOT)/scripts/test_link.sh

# Regenerate the Qt bindings from the installed Qt 6 headers (needs libclang).
bindings: build
	$(ROOT)/target/release/cute-bindgen --out-dir $(ROOT)/bindings/qt6 --overrides $(ROOT)/bindings/qt6/overrides

check-bindings: build
	$(ROOT)/scripts/check_bindings.sh

# The same programs under Clang and with run-time checks on.
variants: build
	CUTE_CXX=clang++ $(ROOT)/scripts/run_examples.sh
	CUTE_CHECKED=1 $(ROOT)/scripts/run_examples.sh

# The samples of docs/TUTORIAL.md and docs/GUIDE.md, run, and the documents checked against them.
docs-test: build
	$(ROOT)/scripts/check_docs.sh

verify: test check-bindings examples testing variants background leaks test-install docs-test

# The website, from site/content to site/out. Needs pandoc 3.
site:
	python3 $(ROOT)/site/build.py

# Compiles the Cute code on the website with the built cutec. To run the
# programs too: python3 site/check.py --run --runner 'CMD {file}'.
site-check: build
	python3 $(ROOT)/site/check.py --cutec $(CUTEC)

# The website under the same prefix as the published one.
site-serve:
	python3 $(ROOT)/site/build.py --out $(ROOT)/build/serve/cutelang
	@echo "http://127.0.0.1:$(PORT)/cutelang/"
	python3 -m http.server --bind 127.0.0.1 --directory $(ROOT)/build/serve $(PORT)

clean:
	rm -rf $(ROOT)/site/out
	cd $(ROOT) && cargo clean
	rm -rf $(ROOT)/build
