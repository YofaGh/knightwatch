# knightwatch server image. Monitors the Linux host it runs on; see
# docker-compose.yml for the mounts that make the host visible.
#
# The build stage runs on the build machine's platform and cross-compiles to the
# target platform, so an arm64 image never builds Rust under emulation.

FROM --platform=$BUILDPLATFORM node:22-bookworm-slim AS node

FROM --platform=$BUILDPLATFORM rust:1-bookworm AS build
ARG TARGETARCH

# build.rs runs `npm install` and `npm run build` for the dashboard
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm

RUN case "$TARGETARCH" in \
      amd64) echo x86_64-unknown-linux-gnu > /target ;; \
      arm64) echo aarch64-unknown-linux-gnu > /target ;; \
      *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$(cat /target)" \
    && if [ "$TARGETARCH" = arm64 ] && [ "$(uname -m)" != aarch64 ]; then \
         apt-get update \
         && apt-get install -y --no-install-recommends gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
         && rm -rf /var/lib/apt/lists/*; \
       fi
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc

WORKDIR /src
COPY . .
# dashboard/dist is never in the context, but a warm target cache would skip the
# build script that makes it; touching package.json makes the script run again.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=knightwatch-target-$TARGETARCH \
    touch dashboard/package.json \
    && cargo build --release --locked -p knightwatch \
        --no-default-features --features container --target "$(cat /target)" \
    && cp "target/$(cat /target)/release/knightwatch" /knightwatch

FROM gcr.io/distroless/cc-debian12 AS cc

# glibc and CA certificates only: no shell, package manager, perl or OpenSSL (the
# binary carries its own). Same Debian release as the build stage, so glibc matches.
FROM gcr.io/distroless/base-nossl-debian12
# the only other library the binary links (readelf: libgcc_s, libm, libc)
COPY --from=cc /lib/*-linux-gnu/libgcc_s.so.1 /usr/local/lib/knightwatch/
COPY --from=build /knightwatch /usr/local/bin/knightwatch
COPY crates/knightwatch/config.example.toml /usr/share/knightwatch/config.example.toml

# config.toml and secrets.json in /etc/knightwatch; users.json and logs in /var/lib/knightwatch
# zbus defaults to /var/run/dbus/…, but distroless has no /var/run -> /run link
ENV XDG_CONFIG_HOME=/etc \
    XDG_DATA_HOME=/var/lib \
    LD_LIBRARY_PATH=/usr/local/lib/knightwatch \
    DBUS_SYSTEM_BUS_ADDRESS=unix:path=/run/dbus/system_bus_socket
VOLUME ["/etc/knightwatch", "/var/lib/knightwatch"]

# The server shuts down cleanly on Ctrl+C only; docker stop sends SIGTERM by default.
STOPSIGNAL SIGINT

# No default flags: settings come from config.toml, and a flag would override it.
ENTRYPOINT ["knightwatch"]
