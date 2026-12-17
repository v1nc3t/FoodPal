FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
# CA certificates are needed for the HTTPS calls to Open Food Facts (barcode lookups).
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/foodpal /usr/local/bin/foodpal
ENV FOODPAL_DB=/data/foodpal.db
VOLUME /data
EXPOSE 8080
CMD ["foodpal"]
