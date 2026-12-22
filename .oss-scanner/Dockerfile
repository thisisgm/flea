# OSS Scanner build: online here, then scanned with no network. See .oss-scanner/threat_model.md.
# Ubuntu 24.04 is the CI runner, so CI's own dependency script works unchanged.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

# Tools the hosted CI runner has preinstalled (7z runs archive jobs), plus clang and cmake for C test harnesses.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl git python3 build-essential clang cmake pkg-config \
      7zip shared-mime-info desktop-file-utils file unzip xz-utils zip \
    && rm -rf /var/lib/apt/lists/*

# Scanner contract: the checkout lives inside the image, at /src.
COPY . /src
WORKDIR /src

# The same native packages, fonts and pinned ImageMagick as CI, so this list cannot drift from it.
RUN packaging/flea-release-build install-deps \
    && rm -rf /var/lib/apt/lists/* .superpowers

# rustup reads the version and components from rust-toolchain.toml. The links keep cargo on PATH in login shells,
# where Ubuntu's /etc/profile resets it.
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
      | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none \
    && rustup toolchain install \
    && ln -s /usr/local/cargo/bin/* /usr/local/bin/

RUN cargo fetch --locked

# Flea runs as an ordinary user and the scan runs as root. Without these two capabilities, root meets the same
# permission checks a user does, so binaries started by cargo behave as they would in real use.
RUN printf '[target."cfg(unix)"]\nrunner = ["setpriv", "--bounding-set=-dac_override,-dac_read_search"]\n' \
      > "$CARGO_HOME/config.toml"

# Everything below, and every later cargo call in the scan, works without a network.
# Line tables and frame pointers keep backtraces readable; the dev profile has no debug info by default.
ENV CARGO_NET_OFFLINE=true \
    CARGO_INCREMENTAL=0 \
    CARGO_PROFILE_DEV_DEBUG=line-tables-only \
    RUSTFLAGS="-C force-frame-pointers=yes"
RUN cargo build --locked --workspace --all-targets \
    && cargo test --locked --no-run \
    && cargo test --locked -p flea-airdrop --no-run

# Prove the image works offline. A failing test only warns, so it cannot block a scan.
RUN --network=none timeout 900 cargo test --locked --lib --no-fail-fast \
    || echo "WARNING: some tests failed"
