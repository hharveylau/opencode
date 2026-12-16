# Podman workflow for cross-compiling packages/desktop to Windows from WSL/Linux.
#
# Usage (from the repository root):
#   make -f docker/Makefile image
#   make -f docker/Makefile up
#   make -f docker/Makefile build
#   make -f docker/Makefile run
#   make -f docker/Makefile shell

PODMAN ?= podman
CONTAINER ?= opencode-win-cross
IMAGE ?= localhost/opencode-win-cross:latest
CACHE_VOLUME ?= opencode-win-cache
BASE_IMAGE ?= docker.m.daocloud.io/ubuntu:22.04

DOCKER_DIR := $(dir $(abspath $(lastword $(MAKEFILE_LIST))))
REPO ?= $(abspath $(DOCKER_DIR)/..)
TARGET ?= x86_64-pc-windows-msvc
PROFILE ?= dev-fast
FEATURES ?= knobs
CARGO_ARGS ?=
EXE ?= $(REPO)/packages/desktop/target/$(TARGET)/$(PROFILE)/opencode-desktop.exe
PLUGIN_DIR_WIN := $(shell command -v wslpath >/dev/null 2>&1 && wslpath -w "$(REPO)/packages/desktop/plugins" || echo "$(REPO)/packages/desktop/plugins")
RUN_ARGS ?= --live --plugin-hot --plugin-dir '$(PLUGIN_DIR_WIN)'
SCENE ?= session
FIXTURE ?= $(REPO)/packages/desktop/apps/desktop/assets/fixture.json
SNAP ?= $(REPO)/packages/desktop/target/win-$(SCENE).png
WIN_FIXTURE := $(shell command -v wslpath >/dev/null 2>&1 && wslpath -w "$(FIXTURE)" || echo "$(FIXTURE)")
WIN_SNAP := $(shell command -v wslpath >/dev/null 2>&1 && wslpath -w "$(SNAP)" || echo "$(SNAP)")

.PHONY: image up create shell build check run snap version smoke logs stop rm clean

image:
	$(PODMAN) build --build-arg BASE_IMAGE=$(BASE_IMAGE) -f "$(DOCKER_DIR)Dockerfile" -t $(IMAGE) "$(DOCKER_DIR)"

up:
	@if $(PODMAN) container exists $(CONTAINER); then \
		$(PODMAN) start $(CONTAINER) >/dev/null 2>&1 || true; \
	else \
		$(PODMAN) volume create $(CACHE_VOLUME) >/dev/null 2>&1 || true; \
		$(PODMAN) run -d --name $(CONTAINER) \
			--workdir "$(REPO)/packages/desktop" \
			-v "$(REPO):$(REPO)" \
			--mount type=volume,source=$(CACHE_VOLUME),target=/cache \
			$(IMAGE) sleep infinity >/dev/null; \
	fi

shell: up
	$(PODMAN) exec -it --workdir "$(REPO)/packages/desktop" $(CONTAINER) bash

build: up
	$(PODMAN) exec --workdir "$(REPO)/packages/desktop" \
		-e OPENCODE_RUNE_BUNDLE_I18N=1 \
		-e OPENCODE_RUNE_EMBED_PLUGINS=1 \
		-e CARGO_INCREMENTAL=1 \
		$(CONTAINER) \
		cargo xwin build --locked --target $(TARGET) --profile $(PROFILE) \
			-p opencode-desktop --no-default-features --features $(FEATURES) $(CARGO_ARGS)

check: up
	$(PODMAN) exec --workdir "$(REPO)/packages/desktop" \
		-e OPENCODE_RUNE_BUNDLE_I18N=1 \
		-e OPENCODE_RUNE_EMBED_PLUGINS=1 \
		$(CONTAINER) \
		cargo xwin check --locked --target $(TARGET) --profile $(PROFILE) \
			-p opencode-desktop --no-default-features --features $(FEATURES) $(CARGO_ARGS)

run: build
	cd "$(REPO)/packages/desktop" && "$(EXE)" $(RUN_ARGS) $(ARGS)

snap: build
	cd "$(REPO)/packages/desktop" && "$(EXE)" --fixture '$(WIN_FIXTURE)' --scene $(SCENE) --snap '$(WIN_SNAP)' $(ARGS)
	@echo "snapshot: $(SNAP)"

version: build
	"$(EXE)" --version

smoke: build
	"$(EXE)" --version

logs:
	$(PODMAN) logs -f $(CONTAINER)

stop:
	-$(PODMAN) stop $(CONTAINER)

rm:
	-$(PODMAN) rm -f $(CONTAINER)

clean: rm
	-$(PODMAN) rmi $(IMAGE)
