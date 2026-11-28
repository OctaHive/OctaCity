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
    printf 'manifest_version = 1\nadapter_id = "git"\nexecutable = "adapter"\nexecutable_sha256 = "%s"\n[protocol]\nmin = 1\nmax = 1\n[capabilities]\nlist_references = true\nread_commit = true\nlist_tree = true\nread_file = true\nread_files = true\nresolve_revision = true\n' "$digest" > "$vcs/adapter.toml"; \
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
    cargo run --quiet --locked -p octacity-server-api-rest --example export_openapi > /out/openapi.json; \
    cp target/debug/examples/export_openapi.d /out/openapi.d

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
FROM ui-builder AS ui-verification
ENV PLAYWRIGHT_BROWSERS_PATH=/opt/octacity/ui-verification/browsers
COPY deployment/local-stand/delivery-ui-environment.mjs /opt/octacity/ui-verification/prepare.mjs
COPY --from=openapi-builder /out/openapi.d /tmp/octacity-openapi.d
WORKDIR /workspace/ui
RUN --mount=type=bind,target=/workspace/octacity \
    set -eu; \
    corepack pnpm exec playwright install --with-deps --only-shell chromium; \
    apt-get update; apt-get install --no-install-recommends -y git ca-certificates python3; \
    rm -rf /var/lib/apt/lists/*; \
    mv node_modules /opt/octacity/ui-verification/node_modules; \
    mv .generated /opt/octacity/ui-verification/generated; \
    node /opt/octacity/ui-verification/prepare.mjs freeze /opt/octacity/ui-verification /workspace/octacity /tmp/octacity-openapi.d; \
    /usr/bin/unshare --version; /usr/bin/mount --version; git --version; python3 --version; \
    chmod -R a-w /opt/octacity/ui-verification; \
    rm -rf /workspace/ui /tmp/octacity-openapi.d
WORKDIR /
