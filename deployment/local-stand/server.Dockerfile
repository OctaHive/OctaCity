ARG RUST_IMAGE=scratch
ARG NODE_IMAGE=scratch
ARG NGINX_IMAGE=scratch
ARG ALPINE_IMAGE=scratch
ARG GUEST_RUST_IMAGE=scratch

FROM ${GUEST_RUST_IMAGE} AS factory-control-builder
# Use the image's pinned compiler without installing development clippy/rustfmt.
ENV RUSTUP_TOOLCHAIN=${RUST_VERSION}
WORKDIR /workspace
COPY --from=octa-source . /workspace/octa
COPY . /workspace/octacity
WORKDIR /workspace/octacity
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,id=octacity-factory-control,target=/workspace/octacity/target,sharing=locked \
    set -eu; \
    cargo build --locked --release -p octacity-lifecycle --bin octacity-protected-reader --bin octacity-codex-reader; \
    mkdir -p /out; \
    cp target/release/octacity-protected-reader target/release/octacity-codex-reader /out/

FROM ${RUST_IMAGE} AS rust-builder
ENV RUSTUP_TOOLCHAIN=${RUST_VERSION}
WORKDIR /workspace
COPY --from=octa-source . /workspace/octa
COPY . /workspace/octacity
WORKDIR /workspace/octacity

FROM rust-builder AS server-builder
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/workspace/octacity/target,sharing=locked \
    set -eu; \
    cargo build --locked --release -p octacity-server -p octacity-github -p octacity-vcs-git --bins; \
    cargo build --manifest-path /workspace/octa/Cargo.toml --target-dir /workspace/octacity/target --locked --release -p octa_plugin_codex --bin octa_plugin_codex; \
    for executable in octacity-server octacity-github octacity-vcs-git octa_plugin_codex; do \
      binary=target/release/$executable; \
      install -D -m 0755 "$binary" "/out/rootfs/usr/local/bin/$executable"; \
      ldd "$binary" | awk '{ for (field = 1; field <= NF; field++) if ($field ~ /^\//) print $field }' | \
        sort -u | while IFS= read -r library; do cp --parents -L "$library" /out/rootfs; done; \
    done; \
    for executable in /usr/bin/git /usr/lib/git-core/git-remote-http; do \
      install -D -m 0755 "$executable" "/out/rootfs$executable"; \
      ldd "$executable" | awk '{ for (field = 1; field <= NF; field++) if ($field ~ /^\//) print $field }' | \
        sort -u | while IFS= read -r library; do cp --parents -L "$library" /out/rootfs; done; \
    done; \
    cp /out/rootfs/usr/lib/git-core/git-remote-http /out/rootfs/usr/lib/git-core/git-remote-https; \
    vcs=/out/rootfs/usr/local/lib/octacity/vcs/git; \
    mkdir -p "$vcs/credentials"; \
    chmod 0700 "$vcs" "$vcs/credentials"; \
    install -m 0700 target/release/octacity-vcs-git "$vcs/adapter"; \
    digest=$(sha256sum "$vcs/adapter" | cut -d ' ' -f 1); \
    printf 'manifest_version = 1\nadapter_id = "git"\nexecutable = "adapter"\nexecutable_sha256 = "%s"\n[protocol]\nmin = 1\nmax = 1\n[capabilities]\nlist_references = true\nread_commit = true\nlist_tree = true\nread_file = true\nread_files = true\nread_candidate_files = true\nresolve_revision = true\n' "$digest" > "$vcs/adapter.toml"; \
    printf 'config_version = 1\ngit_path = "/usr/bin/git"\ncredential_directory = "credentials"\n' > "$vcs/git-adapter.toml"; \
    chmod 0600 "$vcs/adapter.toml" "$vcs/git-adapter.toml"; \
    chown -R 65532:65532 /out/rootfs/usr/local/lib/octacity/vcs; \
    mkdir -p /out/rootfs/etc; \
    cp /etc/nsswitch.conf /out/rootfs/etc/nsswitch.conf; \
    install -D -m 0644 /etc/ssl/certs/ca-certificates.crt /out/rootfs/etc/ssl/certs/ca-certificates.crt; \
    printf 'octacity:x:65532:65532:OctaCity:/nonexistent:/sbin/nologin\n' > /out/rootfs/etc/passwd; \
    printf 'octacity:x:65532:\n' > /out/rootfs/etc/group

FROM ${ALPINE_IMAGE} AS server
ARG OCTACITY_VERSION
ARG OCTACITY_REVISION
ARG OCTA_REVISION
ARG OCTA_SOURCE_SHA256
LABEL org.opencontainers.image.title="OctaCity server" \
      org.opencontainers.image.version="${OCTACITY_VERSION}" \
      org.opencontainers.image.revision="${OCTACITY_REVISION}" \
      dev.octacity.octa.revision="${OCTA_REVISION}" \
      dev.octacity.octa.source-sha256="${OCTA_SOURCE_SHA256}"
COPY --from=server-builder /out/rootfs /
COPY --from=factory-control-builder --chmod=0555 /out/ /usr/local/lib/octacity/factory-tools/
COPY --chmod=0755 deployment/local-stand/server-entrypoint.sh /usr/local/bin/octacity-server-entrypoint
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/octacity-server-entrypoint"]

FROM rust-builder AS openapi-builder
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/workspace/octacity/target,sharing=locked \
    set -eu; \
    mkdir -p /out; \
    fetch_home=$(mktemp -d); \
    mkdir -p "$fetch_home/registry" /usr/local/cargo/registry/cache /usr/local/cargo/registry/index; \
    ln -s /usr/local/cargo/registry/cache "$fetch_home/registry/cache"; \
    ln -s /usr/local/cargo/registry/index "$fetch_home/registry/index"; \
    CARGO_HOME="$fetch_home" cargo fetch --locked; \
    rm -rf "$fetch_home"; \
    cargo run --quiet --locked -p octacity-server-api-rest --example export_openapi > /out/openapi.json; \
    python3 deployment/local-stand/pack-cargo-registry.py /usr/local/cargo/registry Cargo.lock /out/api-registry; \
    cp target/debug/examples/export_openapi.d /out/openapi.d

# Only verification needs the offline exporter toolchain; the gateway keeps its
# static-only runtime and does not retain these compiler/source cache layers.
FROM openapi-builder AS ui-api-tools
COPY --from=openapi-builder /out/api-registry/ /out/ui-api-tools/cargo/registry/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=bind,from=ui-cargo-locks,target=/target-locks \
    set -eu; \
    compat=deployment/local-stand/delivery-cargo-compat.lock; \
    python3 deployment/local-stand/pack-cargo-registry.py add-approved /usr/local/cargo/registry \
        "$compat" /out/ui-api-tools/cargo/registry; \
    for lock in /target-locks/*.lock; do \
        [ -f "$lock" ] || continue; \
        python3 deployment/local-stand/pack-cargo-registry.py add-approved /usr/local/cargo/registry \
            "$lock" /out/ui-api-tools/cargo/registry Cargo.lock "$compat"; \
    done; \
    mkdir -p /out/ui-api-tools/rust/bin /out/ui-api-tools/cargo; \
    cp "$(rustup which cargo)" "$(rustup which rustc)" "$(rustup which rustdoc)" /out/ui-api-tools/rust/bin/; \
    cp -a "$(rustc --print sysroot)/lib" /out/ui-api-tools/rust/; \
    strip --strip-unneeded /out/ui-api-tools/rust/bin/* \
        /out/ui-api-tools/rust/lib/librustc_driver-*.so /out/ui-api-tools/rust/lib/libLLVM.so.*

FROM ${NODE_IMAGE} AS ui-builder
WORKDIR /workspace/ui
COPY ui/package.json ui/pnpm-lock.yaml ui/.npmrc ui/.node-version ./
RUN --mount=type=cache,target=/root/.cache/node/corepack,sharing=locked \
    --mount=type=cache,target=/pnpm/store,sharing=locked \
    set -eu; \
    corepack enable; \
    pnpm_config_store_dir=/pnpm/store corepack pnpm install --frozen-lockfile --ignore-scripts
COPY ui/ ./
COPY --from=openapi-builder /out/openapi.json /tmp/octacity-openapi.json
RUN set -eu; \
    OCTACITY_OPENAPI_SCHEMA_FILE=/tmp/octacity-openapi.json corepack pnpm api:generate; \
    corepack pnpm build

FROM ${NGINX_IMAGE} AS gateway
ARG OCTACITY_VERSION
ARG OCTACITY_REVISION
ARG NODE_VERSION
ARG PNPM_VERSION
LABEL org.opencontainers.image.title="OctaCity local gateway" \
      org.opencontainers.image.version="${OCTACITY_VERSION}" \
      org.opencontainers.image.revision="${OCTACITY_REVISION}" \
      dev.octacity.node.version="${NODE_VERSION}" \
      dev.octacity.pnpm.version="${PNPM_VERSION}"
COPY --from=ui-builder /workspace/ui/dist/ /srv/octacity-ui/
COPY deployment/console/nginx/cache-map.conf /etc/nginx/octacity-console/cache-map.conf
COPY deployment/console/nginx/routes.conf /etc/nginx/octacity-console/routes.conf
COPY deployment/console/nginx/security-headers.conf /etc/nginx/octacity-console/security-headers.conf
COPY deployment/local-stand/nginx.conf /etc/nginx/nginx.conf
COPY deployment/local-stand/management-upstream.conf /etc/nginx/octacity-management-upstream.conf
USER 101:101
EXPOSE 8443
ENTRYPOINT ["nginx"]
CMD ["-g", "daemon off;"]

# An installed verification toolchain, separate from the static gateway. Candidate
# checks use these locked dependencies and browsers offline in a disposable copy.
FROM ${NODE_IMAGE} AS ui-verification-runtime
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/octacity/ui-verification/browsers \
    COREPACK_HOME=/opt/octacity/ui-verification/corepack \
    COREPACK_ENABLE_NETWORK=0
RUN --mount=type=bind,from=ui-builder,source=/workspace/ui/node_modules,target=/workspace/ui/node_modules \
    set -eu; \
    /workspace/ui/node_modules/.bin/playwright install --with-deps --only-shell chromium; \
    apt-get update; apt-get install --no-install-recommends -y git ca-certificates python3 gcc libc6-dev; \
    rm -rf /var/lib/apt/lists/*; \
    printf '#!/bin/sh\nexport COREPACK_HOME=/opt/octacity/ui-verification/corepack COREPACK_ENABLE_NETWORK=0\nexec /usr/local/bin/corepack pnpm "$@"\n' > /usr/local/bin/pnpm; \
    chmod 0755 /usr/local/bin/pnpm; \
    /usr/bin/unshare --version; /usr/bin/mount --version; git --version; python3 --version; \
    chmod -R a-w /opt/octacity/ui-verification/browsers

# Collect a read-only payload separately so COPY/chmod and dependency installation
# do not duplicate compilers or node_modules in the retained guest archive.
FROM ui-builder AS ui-verification-content
COPY deployment/local-stand/delivery-ui-environment.mjs /opt/octacity/ui-verification/prepare.mjs
COPY deployment/local-stand/delivery-cargo-failure.mjs /opt/octacity/ui-verification/
COPY --from=openapi-builder /out/openapi.d /tmp/octacity-openapi.d
COPY --from=ui-api-tools /out/ui-api-tools/ /opt/octacity/ui-verification/
COPY --from=ui-octa-sources . /opt/octacity/ui-verification/octa-sources/
RUN --mount=type=bind,target=/workspace/octacity \
    set -eu; \
    mv node_modules /opt/octacity/ui-verification/node_modules; \
    mv .generated /opt/octacity/ui-verification/generated; \
    mv /root/.cache/node/corepack /opt/octacity/ui-verification/corepack; \
    COREPACK_HOME=/opt/octacity/ui-verification/corepack COREPACK_ENABLE_NETWORK=0 \
        corepack prepare "$(node -p 'require("./package.json").packageManager')" --activate; \
    node /opt/octacity/ui-verification/prepare.mjs freeze /opt/octacity/ui-verification /workspace/octacity /tmp/octacity-openapi.d; \
    chmod -R a+rX,a-w /opt/octacity/ui-verification; \
    rm -rf /workspace/ui /tmp/octacity-openapi.d

FROM ui-verification-runtime AS ui-verification
COPY --from=ui-verification-content /opt/octacity/ui-verification/ /opt/octacity/ui-verification/
RUN set -eu; \
    for executable in cargo rustc rustdoc; do \
        ln -s "/opt/octacity/ui-verification/rust/bin/$executable" "/usr/local/bin/$executable"; \
        "$executable" --version; \
    done
WORKDIR /
