# Build: docker build -t eesd-import backend-rs
FROM rust:1-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake nasm && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock gitattributes ./
COPY src src
RUN cargo build --release --locked

# Distroless: glibc and CA certificates only. No shell, no package manager.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/eesd-import /usr/local/bin/eesd-import
WORKDIR /tmp
EXPOSE 8000
CMD ["eesd-import", "8000"]
