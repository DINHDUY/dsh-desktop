PNPM ?= pnpm
ARGS ?=

.DEFAULT_GOAL := help

TASKS := dev dev-ui format format-check lint typecheck version-check check \
	test test-ui test-podman test-native docs-check audit \
	build build-ui build-native build-installer \
	resources-prepare resources-verify runtime-prepare runtime-configure \
	release-configure release-metadata release-native

.PHONY: help install $(TASKS)

help:
	@echo "Usage: make <target> [PNPM=pnpm] [ARGS='...']"
	@echo "Development: install dev dev-ui"
	@echo "Checks: check format-check lint typecheck version-check test test-ui test-podman test-native docs-check audit"
	@echo "Requires Podman: test-podman and test-native honour DSH_TEST_CONNECTION/DSH_TEST_PROVIDER/DSH_TEST_TOOLS_ARCHIVE"
	@echo "Formatting: format"
	@echo "Builds: build build-ui build-native build-installer"
	@echo "Resources: resources-prepare resources-verify"
	@echo "Runtime: runtime-prepare runtime-configure"
	@echo "Release: release-configure release-metadata release-native"

install:
	"$(PNPM)" install --frozen-lockfile $(ARGS)

$(TASKS):
	"$(PNPM)" run $(subst -,:,$@) $(ARGS)
