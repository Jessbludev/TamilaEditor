# Entry point of the platform layer of the Tamila Editor Lab.
#
#   make            build the tools (zig build at the repository root)
#   make test       run the unit tests
#   make scan       run the publication gate over the repository
#   make release    generate the publication binaries
#   make abi-check  check the C ABI from C (header, link, status codes)
#   make targets    list the target profiles
#   make clean      remove the generated binaries
#
# The target profiles are the source of truth: platform/targets/<id>.json.
# The core that is published is the vendored serialization core,
# third_party/kati/zig; it stays freestanding.

KATI_ROOT ?= $(abspath $(CURDIR)/..)
ZIG       ?= zig
CC        ?= cc

.PHONY: all build test scan release abi-check targets clean matrix

all: build

build:
	cd $(KATI_ROOT) && $(ZIG) build

test:
	cd $(KATI_ROOT) && $(ZIG) build platform-test

scan:
	cd $(KATI_ROOT) && $(ZIG) build platform-scan

release:
	cd $(KATI_ROOT) && $(ZIG) build platform-release

abi-check:
	@mkdir -p $(CURDIR)/binary/abi
	cd $(KATI_ROOT) && $(ZIG) build-lib -static --name kati_build_sdk \
		--dep profiles --dep toolchain \
		-Mroot=platform/sdk/src/abi.zig \
		-Mprofiles=platform/sdk/src/profiles.zig --dep profiles \
		-Mtoolchain=platform/sdk/src/toolchain.zig --dep profiles \
		-femit-bin=$(CURDIR)/binary/abi/libkati_build_sdk.a
	$(CC) -std=c11 -Wall -Wextra -no-pie -I $(CURDIR)/sdk/include \
		$(CURDIR)/sdk/tests/abi_probe.c $(CURDIR)/binary/abi/libkati_build_sdk.a \
		-o $(CURDIR)/binary/abi/abi_probe -lpthread -ldl -lm
	cd $(KATI_ROOT) && $(CURDIR)/binary/abi/abi_probe

targets:
	@ls $(CURDIR)/targets/*.json | sed 's|.*/||; s|.json$$||'

matrix:
	@$(MAKE) --no-print-directory -f $(CURDIR)/device.mk kati-matrix

clean:
	rm -rf $(CURDIR)/binary/out $(CURDIR)/binary/abi $(KATI_ROOT)/zig-out $(KATI_ROOT)/.zig-cache
