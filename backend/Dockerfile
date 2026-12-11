# The default image: a static binary (musl) on an empty image. It holds no
# system package, so the Trivy gate of the deploy workflow has nothing to
# refuse. Dockerfile.distroless is the glibc image.
# Build: docker build -t eesd-import:static backend-rs
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc g++ make cmake nasm perl linux-headers ca-certificates
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
# On Alpine, Rust links the C runtime, mozjpeg, libwebp and aws-lc statically.
RUN cargo build --release --locked
# Each request writes its upload to /tmp: `scratch` has no folder. In the
# cluster, a volume is mounted there. Nothing else is written.
RUN mkdir /rootfs && mkdir -m 1777 /rootfs/tmp

FROM scratch
# rustls reads the CA roots from this file.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /src/target/release/eesd-import /eesd-import
COPY --from=build /rootfs/ /
USER 65532:65532
EXPOSE 8000
CMD ["/eesd-import", "8000"]
