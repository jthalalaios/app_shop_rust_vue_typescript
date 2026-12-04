# syntax=docker/dockerfile:1.7
#
# Production image of the Rust API. One image, every role (chosen by the container args):
#   serve                        HTTP API (default)
#   migrate                      release step: migrations (Kubernetes init container)
#   db:seed                      demo data (refused in production without --force)
#   users:bulk-seed <n>          load-test users
#   users:create-admin <e> <n>   first admin (ADMIN_PASSWORD from the environment)
#   healthcheck                  container probe (no shell / curl in the image)
#
# Build from the repository root:
#   docker build -f deploy/docker/api.Dockerfile -t shop/api:<tag> .
#
# Nothing environment specific is baked in: all configuration comes from env vars at runtime.

ARG RUST_IMAGE=rust:1.100.1-slim-trixie
ARG RUNTIME_IMAGE=gcr.io/distroless/cc-debian13:nonroot

# ------------------------------------------------------------------------ build
FROM ${RUST_IMAGE} AS build
WORKDIR /src

# Dependencies first, in their own layer: source edits do not recompile ~250 crates
COPY rust-api/Cargo.toml rust-api/Cargo.lock ./
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    mkdir src && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src target/release/api target/release/deps/api-* target/release/.fingerprint/shop-api-*

COPY rust-api/ ./
# touch: the real sources must be newer than the placeholder build above
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    touch src/main.rs \
    && cargo build --release --locked \
    && install -D -m 0555 target/release/api /out/api

# ---------------------------------------------------------------------- runtime
# distroless/cc: glibc + CA certificates only. No shell, no package manager, uid 65532.
FROM ${RUNTIME_IMAGE} AS runtime
COPY --from=build /out/api /app/api
USER 65532:65532
ENV APP_HOST=0.0.0.0 \
    APP_PORT=8000 \
    APP_ENV=production
EXPOSE 8000
HEALTHCHECK --interval=10s --timeout=5s --start-period=30s --retries=3 CMD ["/app/api", "healthcheck"]
ENTRYPOINT ["/app/api"]
CMD ["serve"]
