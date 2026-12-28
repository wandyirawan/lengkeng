-- 0002_event_outbox.sql (tiket #1, pola salak 0003)
-- Transactional outbox: baris ditulis DI TRANSAKSI YANG SAMA dengan
-- insert/update master; worker (src/events.rs) mem-poll baris unpublished
-- dan mem-publish-nya ke NATS lalu menandai published_at. At-least-once,
-- dedupe server lewat header `Nats-Msg-Id: <event_id>`.

CREATE TABLE event_outbox (
    id           UUID PRIMARY KEY DEFAULT uuidv7(),
    event_id     UUID NOT NULL,
    topic        TEXT NOT NULL
                 CHECK (topic ~ '^rumman\.catalog\.[a-z0-9_]+(\.[a-z0-9_]+)*$'),
    payload      JSONB NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at TIMESTAMPTZ
);

CREATE INDEX idx_event_outbox_unpublished
    ON event_outbox (created_at, id)
    WHERE published_at IS NULL;
