FROM rust:1.99-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && echo "" > src/lib.rs \
    && cargo build --release --target x86_64-unknown-linux-musl --bin ferritina \
    && rm -rf src
COPY src src
COPY ui ui
RUN touch src/main.rs src/lib.rs \
    && cargo build --release --target x86_64-unknown-linux-musl --bin ferritina

FROM gcr.io/distroless/static:nonroot AS runtime
COPY --from=build /src/target/x86_64-unknown-linux-musl/release/ferritina /usr/local/bin/ferritina
USER nonroot:nonroot
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/ferritina", "serve"]

FROM alpine:3.20 AS backup
RUN apk add --no-cache sqlite aws-cli
COPY scripts/backup.sh /usr/local/bin/backup.sh
RUN chmod +x /usr/local/bin/backup.sh
ENTRYPOINT ["/bin/sh", "-c"]
CMD ["while true; do /usr/local/bin/backup.sh; sleep 3600; done"]
