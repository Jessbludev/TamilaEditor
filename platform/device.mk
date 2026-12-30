# Device and target matrix of the kati Build SDK.
#
# The matrix is derived from platform/targets/*.json. This file names the
# families and the rules that apply to them; the JSON profiles carry the
# per target detail.

KATI_TARGET_DIR ?= platform/targets

# Families and what they need.
#   desktop  - host toolchain (Zig cross compiles), CLI included
#   mobile   - vendor SDK (NDK, Xcode), licence required
#   web      - no OS: the core is freestanding, no CLI
#   console  - vendor SDK under NDA, never redistributable

KATI_FAMILIES := desktop mobile web console

# Targets that publish the host CLI in addition to the static library.
KATI_CLI_TARGETS := linux-x64 linux-arm64 linux-musl macos-arm64 macos-x64

# Targets that publish only the freestanding static library.
KATI_LIB_ONLY_TARGETS := windows-x64 windows-arm64 web-wasm

# Console targets: the SDK is under NDA, so the profile documents the contract
# and the build happens in a private repository with the licensed toolchain.
KATI_CONSOLE_TARGETS := ps5 switch xbox-series

# Environment variables that must point at a licensed SDK.
KATI_SDK_VARS := ANDROID_NDK_HOME DEVELOPER_DIR KATI_SDK_PS5 KATI_SDK_SWITCH KATI_SDK_XBOX

.PHONY: kati-matrix kati-targets kati-sdk-check

kati-matrix:
	@for t in $(KATI_TARGETS); do echo "$$t"; done

kati-targets:
	@ls $(KATI_TARGET_DIR)/*.json | sed 's|.*/||; s|.json$$||'

kati-sdk-check:
	@for v in $(KATI_SDK_VARS); do \
		if [ -n "$$(eval echo \$$$$v)" ]; then echo "$$v: presente"; else echo "$$v: ausente"; fi; \
	done
