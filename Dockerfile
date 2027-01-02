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

