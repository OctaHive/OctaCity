CREATE TABLE factory_publication_write_reservations (
  attempt_id UUID PRIMARY KEY REFERENCES factory_node_attempts(id),
  fence BYTEA NOT NULL CHECK (octet_length(fence) = 32),
  reservation_id BYTEA NOT NULL CHECK (octet_length(reservation_id) = 32)
);
