# 1v1 Rust Sniper AI Arena helpers.
# Usage from repository root:
#   make -f extras/1v1rustai/Makefile arena A=osprey B=grok
#   make -f extras/1v1rustai/Makefile arena-video A=kestrel B=default

ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/../..)
FORGE_BIN := $(or $(shell command -v forge 2>/dev/null),$(wildcard $(HOME)/.forge/bin/forge))
CARGO ?= $(if $(FORGE_BIN),$(FORGE_BIN),cargo)
PROFILE ?= play
PROFILE_ARG := --profile $(PROFILE)

-include $(ROOT)/.env
export IW4L_GAMES

A ?= default
B ?= default
NAME_A ?= $(A)_1
NAME_B ?= $(B)_2
SCORE ?= 1000
TIME_MIN ?= 10
SEED ?= 1
CLASS ?= rust_sniper
ARENA_ZONE ?= mp_rust
FPS ?= 30
SIMS ?= 1
OUT ?=
ARENA_COLORS = $(if $(COLOR_A),--color-a '$(COLOR_A)') $(if $(COLOR_B),--color-b '$(COLOR_B)')
OUT_ARG = $(if $(OUT),--out '$(OUT)',)

.PHONY: arena arena-video brains help

require-games:
	@test -n "$(IW4L_GAMES)" || { echo "IW4L_GAMES is not set (configure .env)"; exit 1; }

brains:
	cd $(ROOT) && $(CARGO) build $(PROFILE_ARG) -p launcher --features arena-brains

arena: require-games
	cd $(ROOT) && IW4L_SOUND=off IW4L_PERF=1 IW4L_FAST_TICK=1 IW4L_BOT_CLASS=$(CLASS) IW4L_BOT_SEED=$(SEED) IW4L_SCRIPT_DVARS="set scr_dm_scorelimit $(SCORE); set scr_dm_timelimit $(TIME_MIN); set scr_game_allowkillcam 0" $(CARGO) run $(PROFILE_ARG) -p launcher --features arena-brains -- --gametype dm serve $(ARENA_ZONE) --cmds 'wait world; force_match_start; bot add 1 brain=$(A) name=$(NAME_A); bot add 1 brain=$(B) name=$(NAME_B); wait match_end; bot stats; quit'
	cd $(ROOT) && $(CARGO) run -q -p xtask -- query extras/1v1rustai/perfetto/arena_bots.sql
	cd $(ROOT) && $(CARGO) run -q -p xtask -- query extras/1v1rustai/perfetto/arena_notes.sql

arena-video: require-games
	cd $(ROOT) && python3 $(ROOT)/extras/1v1rustai/arena-video.py $(A) $(B) --name-a '$(NAME_A)' --name-b '$(NAME_B)' $(ARENA_COLORS) --score $(SCORE) --time-min $(TIME_MIN) --seed $(SEED) --sims $(SIMS) --zone $(ARENA_ZONE) --class-preset $(CLASS) --fps $(FPS) --profile $(PROFILE) $(OUT_ARG)

help:
	@echo "make -f extras/1v1rustai/Makefile arena [A=osprey] [B=grok] [SCORE=1000] [SEED=1]"
	@echo "make -f extras/1v1rustai/Makefile arena-video A=kestrel B=default [SCORE=1000] [FPS=30] [SIMS=1] [COLOR_A=RRGGBB COLOR_B=RRGGBB]"
