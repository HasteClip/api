# Built by GitHub Actions (.github/workflows/ci.yml) and run by Coolify.
# cargo-chef builds the dependencies in a layer of their own, so a change to
# our code doesn't rebuild them. The web app is built in a stage of its own,
# then embedded in the server's binary (see `web.rs`).

# The web app (web/) is built first, and built into the binary.
FROM node:22.21.1-trixie-slim AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM lukemathwalker/cargo-chef:latest-rust-1-trixie AS chef
WORKDIR /src

FROM chef AS plan
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=plan /src/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
COPY --from=web /web/dist web/dist
RUN cargo build --release --locked

FROM debian:trixie-slim
# ca-certificates for HTTPS to the bucket; curl for Coolify's health check.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 api
COPY --from=build /src/target/release/hasteclip-api /usr/local/bin/hasteclip-api
USER api
ENV PORT=8080
EXPOSE 8080
CMD ["hasteclip-api"]
