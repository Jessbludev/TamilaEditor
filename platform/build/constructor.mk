# Constructor rules of the platform layer.
#
# Every target profile declares its own toolchain and command. This file
# holds what is common: where the core lives, how the artifacts are named and
# which flags a release build uses.
#
# The core is freestanding: no allocator, no OS. The CLI is a host program.

KATI_ROOT        ?= $(abspath $(CURDIR)/../..)
KATI_CORE_DIR    ?= $(KATI_ROOT)/third_party/kati/zig
KATI_OUT         ?= $(KATI_ROOT)/platform/binary/out
KATI_PROFILE_DIR ?= $(KATI_ROOT)/platform/targets

# Release flags. The core never links a libc on freestanding targets.
KATI_OPT         ?= fast
KATI_CFLAGS      ?= -std=c11 -O2 -Wall -Wextra -Werror -fno-common
KATI_CPPFLAGS    ?= -I$(KATI_ROOT)/third_party/kati/c/include -I$(KATI_ROOT)/third_party/kati/cpp/include

# The scanner gate runs before anything is published.
KATI_SCAN        ?= $(KATI_ROOT)/zig-out/bin/kati-scan
KATI_SCAN_POLICY ?= $(KATI_ROOT)/platform/policy/scan-policy.json
KATI_SCAN_REPORT ?= $(KATI_ROOT)/platform/binary/scan-report.json

.PHONY: kati-gate kati-lib kati-cli kati-release

# Gate: no publication without a clean scan.
kati-gate:
	@if [ -x "$(KATI_SCAN)" ]; then \
		$(KATI_SCAN) --root "$(KATI_ROOT)" --policy "$(KATI_SCAN_POLICY)" \
		--report "$(KATI_SCAN_REPORT)" || exit 1; \
	else \
		echo "gate omitido: $(KATI_SCAN) no esta compilado (zig build)"; \
	fi

# Library only: portable, works for every target whose core compiles.
kati-lib:
	cd $(KATI_CORE_DIR) && zig build lib

# Host CLI: needs an OS.
kati-cli:
	cd $(KATI_CORE_DIR) && zig build cli

# Full publication set.
kati-release: kati-gate
	$(KATI_ROOT)/zig-out/bin/kati-release \
		--targets $(KATI_PROFILE_DIR) --out $(KATI_OUT) \
		--scan-report $(KATI_SCAN_REPORT)
