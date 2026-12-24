FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
# CA certificates are needed for the HTTPS calls to Open Food Facts (barcode lookups).
# FoodPal runs as the user "foodpal" (see docker-entrypoint.sh), not as root.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --user-group --home-dir /data --shell /usr/sbin/nologin foodpal
COPY --from=build /app/target/release/foodpal /usr/local/bin/foodpal
COPY docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
ENV FOODPAL_DB=/data/foodpal.db
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["docker-entrypoint.sh"]
CMD ["foodpal"]
