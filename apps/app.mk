# The targets of every application in this folder. Its Makefile sets APP, the
# name of the executable, and includes this file.
#
#   make run                     builds what changed and starts the program
#   make run ARGS="a.txt b.txt"  passes arguments
#   make test                    builds and runs the tests
#   make clean                   removes the build folder
#
# JOBS=4 limits how many compilers run at once.

.DEFAULT_GOAL := build
.PHONY: build run test clean

ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/..)
BUILD := $(ROOT)/build/apps/$(notdir $(CURDIR))
JOBS ?= $(shell nproc)

# A copy of QCoro that the examples downloaded saves a second download.
QCORO := $(wildcard $(ROOT)/build/examples-default/_deps/qcoro-src)

build: $(BUILD)/build.ninja
	@$(MAKE) --no-print-directory -C $(ROOT) build
	cmake --build $(BUILD) --target $(APP) -j $(JOBS)

$(BUILD)/build.ninja: CMakeLists.txt
	@$(MAKE) --no-print-directory -C $(ROOT) build
	cmake -S . -B $(BUILD) -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=$(ROOT)/cmake \
		$(if $(QCORO),-DFETCHCONTENT_SOURCE_DIR_QCORO=$(QCORO))
	@touch $@

run: build
	$(BUILD)/$(APP) $(ARGS)

test: build
	QT_QPA_PLATFORM=offscreen cmake --build $(BUILD) --target check -j $(JOBS)

clean:
	rm -rf $(BUILD)
