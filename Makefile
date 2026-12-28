SHELL := /bin/bash
DB_URL ?= postgres://lengkeng:lengkeng@localhost:5439/lengkeng_dev
export DATABASE_URL := $(DB_URL)

.PHONY: help db nats db-down dev run build test fmt clippy migrate prepare clean

help:            ## daftar target
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-12s %s\n", $$1, $$2}'

db:              ## postgres 18 saja (dev, port 5439)
	docker compose up -d db
	@until docker compose exec -T db pg_isready -U lengkeng -d lengkeng_dev >/dev/null 2>&1; do sleep 0.5; done

nats:            ## nats dev untuk outbox worker (port 4225)
	docker compose up -d nats
	@until docker compose exec -T nats wget -q --spider http://localhost:8222/healthz >/dev/null 2>&1; do sleep 0.5; done
	@echo "nats siap di nats://localhost:4225"

db-down:         ## hentikan database dev
	docker compose down

dev:             ## auto-reload: src/ + migrations/
	cargo watch -w src -w migrations -x "run --bin lengkeng"

run:             ## jalankan server
	cargo run --bin lengkeng

build:           ## build release
	cargo build --release

test:            ## jalankan test (butuh db: make db dulu)
	cargo test

fmt:             ## format kode
	cargo fmt --all

clippy:          ## lint ketat
	cargo clippy --all-targets -- -D warnings

migrate:         ## terapkan migrasi database (sqlx-cli)
	sqlx migrate run

prepare:         ## refresh cache .sqlx (wajib setelah migrasi/query baru)
	cargo sqlx prepare -- --all-targets

clean:
	cargo clean -p lengkeng
