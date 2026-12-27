# li 顶层 Makefile（兼容 build.sh 的常用目标）
SHELL := /bin/bash
export PATH := $(HOME)/.cargo/bin:$(PATH)
LI := compiler/bootstrap/target/release/li

.PHONY: build test selfhost clean hello

build:
	cargo build --release --manifest-path compiler/bootstrap/Cargo.toml

hello: build
	$(LI) run examples/hello.li

test: build
	bash scripts/run_all_tests.sh

selfhost: build
	python3 scripts/selfhost_check.py

clean:
	rm -rf build compiler/bootstrap/target
