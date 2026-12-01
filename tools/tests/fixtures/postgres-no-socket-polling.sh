#!/bin/sh
# Run inside a disposable postgres:18.6-bookworm container with /build on tmpfs.
set -eu

apt-get update -qq
apt-get install -y --no-install-recommends gcc libc6-dev make bison flex curl ca-certificates bzip2

cd /build
archive=postgresql-18.6.tar.bz2
curl -fsSLO "https://ftp.postgresql.org/pub/source/v18.6/$archive"
printf '%s  %s\n' 555610c24d53e4316da5b7d3fc25c279d96856d5e0e23ee308c328c5fa881d9f "$archive" | sha256sum -c -
tar -xf "$archive"
cd postgresql-18.6

# Select the upstream poll implementation and withhold Linux's optional
# disconnect notification, as on poll platforms without POLLRDHUP.
sed -i '/^#include <poll.h>$/a #undef POLLRDHUP' src/backend/storage/ipc/waiteventset.c
grep -q '^#undef POLLRDHUP$' src/backend/storage/ipc/waiteventset.c
CPPFLAGS=-DWAIT_USE_POLL ./configure --quiet --prefix=/build/install \
  --without-icu --without-readline --without-zlib
printf '%s\n' 'Building PostgreSQL without socket disconnect polling'
make -s -j "$(nproc)"
make -s install
make -s -C contrib/pg_trgm install

export PATH="/build/install/bin:$PATH"
export PGDATA=/build/data
exec docker-entrypoint.sh postgres -c "listen_addresses=*"
