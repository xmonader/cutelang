APP := tracker
include ../app.mk

.PHONY: run-server

# The server for the projects in DATA, on 127.0.0.1:$(PORT).
DATA ?= $(BUILD)/server-data
PORT ?= 8713
run-server: $(BUILD)/build.ninja
	cmake --build $(BUILD) --target tracker-server -j $(JOBS)
	mkdir -p $(DATA)
	$(BUILD)/server/tracker-server --port $(PORT) $(DATA)
