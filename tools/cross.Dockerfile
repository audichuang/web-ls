# On a Linux x64 builder, run from the repository root:
# docker build -f tools/cross.Dockerfile --output=target/cross .
FROM rust:1.101.0-bookworm AS toolchain
WORKDIR /src

# The Linux x64 cargo-portable release bundles Clang and the Darwin stubs.
# mimalloc builds its native code through CMake.
RUN apt-get update && apt-get install -y --no-install-recommends cmake \
    && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL --retry 3 -o /tmp/portable.tar.xz \
      https://github.com/messense/cargo-portable/releases/download/v0.11.5/cargo-portable-x86_64-unknown-linux-gnu.tar.xz \
    && echo "5da20b0acbe892ddef31865701dd2729b5e32a81b90df3c2c3a9e43ae2fbca0b  /tmp/portable.tar.xz" | sha256sum -c - \
    && tar -xJf /tmp/portable.tar.xz -C /usr/local/bin --strip-components=1 \
      cargo-portable-x86_64-unknown-linux-gnu/cargo-portable \
    && rm /tmp/portable.tar.xz

COPY rust-toolchain.toml ./
# GNULLVM builds native Windows executables without a Visual Studio SDK.
ENV TARGETS="--target x86_64-unknown-linux-gnu --target aarch64-unknown-linux-gnu \
    --target x86_64-apple-darwin --target aarch64-apple-darwin \
    --target x86_64-pc-windows-gnullvm --target aarch64-pc-windows-gnullvm"
RUN rustup toolchain install --no-self-update && cargo portable prepare $TARGETS

FROM toolchain AS builder
# mimalloc calls SystemFunction036. Its CMake build omits the Windows import library.
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-l advapi32" \
    CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-l advapi32"
COPY Cargo.toml Cargo.lock ./
COPY vendor/tsrs/ vendor/tsrs/
COPY crates/ crates/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo portable build --locked --release -p web_cli $TARGETS

FROM scratch
COPY --from=builder /src/target/x86_64-unknown-linux-gnu/release/web-ls /web-ls-linux-x64
COPY --from=builder /src/target/aarch64-unknown-linux-gnu/release/web-ls /web-ls-linux-arm64
COPY --from=builder /src/target/x86_64-apple-darwin/release/web-ls /web-ls-darwin-x64
COPY --from=builder /src/target/aarch64-apple-darwin/release/web-ls /web-ls-darwin-arm64
COPY --from=builder /src/target/x86_64-pc-windows-gnullvm/release/web-ls.exe /web-ls-windows-x64.exe
COPY --from=builder /src/target/aarch64-pc-windows-gnullvm/release/web-ls.exe /web-ls-windows-arm64.exe
