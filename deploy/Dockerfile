FROM node:24-bookworm-slim AS web
WORKDIR /web
COPY frontend/package*.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY backend ./backend
COPY database ./database
COPY --from=web /web/dist ./frontend/dist
RUN cargo build --locked --release

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /src/target/release/panflix /app/panflix
ENV PANFLIX_BIND=0.0.0.0:8080 PANFLIX_DATA=/app/data TZ=Asia/Shanghai
ENTRYPOINT ["/app/panflix"]
