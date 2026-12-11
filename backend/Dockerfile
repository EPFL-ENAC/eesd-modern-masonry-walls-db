# Images are pinned by digest: a tag can move to other content. Dependabot
# (docker) updates tag and digest together.
FROM rust:1.100.1-alpine3.24@sha256:18f976945a72e7862f00f6aa3b3c96e4abb0db4316dbb098498b0eb1b936c915 AS build
# mozjpeg, libwebp and aws-lc compile C and assembly code.
RUN apk add --no-cache musl-dev gcc g++ make cmake nasm perl linux-headers
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
# On Alpine, Rust links the C runtime, mozjpeg, libwebp and aws-lc statically.
RUN cargo build --release --locked

# Chainguard's static base: CA certificates, the user nonroot (65532), a
# /tmp that every user can write, and a package database, so the Trivy gate
# of the deploy workflow scans a real package list. It has no libc and no
# shell: the binary is static.
FROM cgr.dev/chainguard/static:latest@sha256:9616212efb30553fb3426d2ce6dc82ff0c0199b209052683a76401331b654b80
COPY --from=build /src/target/release/eesd-import /eesd-import
# Each request writes its upload to TMPDIR (/tmp) and removes it. Nothing
# else is written. Mount a disk-backed volume there, sized for the upload
# limits.
USER 65532:65532
EXPOSE 8000
CMD ["/eesd-import", "8000"]
