FROM node:24-bookworm-slim AS web
WORKDIR /source
COPY package.json package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY tsconfig.json vite.config.ts ./
COPY web ./web
RUN npm run build

FROM rust:1.93.1-bookworm AS server
WORKDIR /source
COPY rust-toolchain.toml ./
COPY server ./server
COPY --from=web /source/web/dist ./web/dist
RUN cargo build --locked --release --manifest-path server/Cargo.toml --features bundled-ui

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 taskoutpost \
    && useradd --system --uid 10001 --gid taskoutpost --no-create-home taskoutpost \
    && install -d -o taskoutpost -g taskoutpost /data /config
COPY --from=server /source/server/target/release/taskoutpost /usr/local/bin/taskoutpost
USER 10001:10001
ENV TASKOUTPOST_CONFIG=/config/config.json
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD curl --fail --silent http://127.0.0.1:3000/health || exit 1
ENTRYPOINT ["/usr/local/bin/taskoutpost"]
