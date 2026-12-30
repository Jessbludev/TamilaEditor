# Per target build of the kati Build SDK.
#
#   make -C platform/build TARGET=linux-x64
#
# The target profile is the source of truth: platform/targets/<id>.json.

include constructor.mk

TARGET ?= linux-x64
PROFILE := $(KATI_PROFILE_DIR)/$(TARGET).json

.PHONY: all profile gate build

all: gate build

profile:
	@if [ ! -f "$(PROFILE)" ]; then echo "perfil desconocido: $(TARGET)" >&2; exit 2; fi
	@cat $(PROFILE)

gate: kati-gate

build:
	@if [ ! -f "$(PROFILE)" ]; then echo "perfil desconocido: $(TARGET)" >&2; exit 2; fi
	cd $(KATI_CORE_DIR) && zig build lib
