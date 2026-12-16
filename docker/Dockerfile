# Cross-compile OpenCode Rune (packages/desktop) from Linux to Windows.
# Build through docker/Makefile, or directly with:
#   podman build -f docker/Dockerfile -t localhost/opencode-win-cross:latest docker
ARG BASE_IMAGE=ubuntu:24.04
FROM ${BASE_IMAGE}

ARG RUST_VERSION=1.99.1
ARG ZIG_VERSION=0.17.0
ARG ZIG_SHA256=1cbe9df9f27e6b78d14ccbca43b6703a404ef79ef1c463de901d7f088d4e2026

ENV DEBIAN_FRONTEND=noninteractive \
    LANG=C.UTF-8 \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/usr/local/bin:$PATH

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        clang \
        cmake \
        curl \
        git \
        lld \
        llvm \
        nasm \
        xz-utils \
    && rm -rf /var/lib/apt/lists/* \
    && ln -sf /usr/bin/clang /usr/local/bin/clang-cl \
    && for bin in /usr/lib/llvm-*/bin; do \
        for tool in llvm-rc llvm-lib llvm-ar llvm-nm; do \
            if [ -x "$bin/$tool" ]; then ln -sf "$bin/$tool" "/usr/local/bin/$tool"; fi; \
        done; \
    done

RUN ok=0; \
    for url in \
        "https://ziglang.freetls.fastly.net/zig-x86_64-linux-${ZIG_VERSION}.tar.xz" \
        "https://zig.mirror.mschae23.de/zig/zig-x86_64-linux-${ZIG_VERSION}.tar.xz" \
        "https://zig.squirl.dev/zig-x86_64-linux-${ZIG_VERSION}.tar.xz" \
        "https://ziglang.org/download/${ZIG_VERSION}/zig-x86_64-linux-${ZIG_VERSION}.tar.xz"; do \
        if curl -fsSL --connect-timeout 10 --max-time 90 "$url" -o /opt/zig.tar.xz; then ok=1; break; fi; \
    done; \
    test "$ok" = 1 \
    && echo "${ZIG_SHA256}  /opt/zig.tar.xz" | sha256sum -c - \
    && tar -xJf /opt/zig.tar.xz -C /opt \
    && mv "/opt/zig-x86_64-linux-${ZIG_VERSION}" /opt/zig \
    && rm /opt/zig.tar.xz

# MSVC CRT/SDK paths for Zig's translate-c, which does not read C_INCLUDE_PATH for
# cross-compilation targets. The files live under the cargo-xwin cache volume at /cache.
RUN printf '%s\n' \
        'include_dir=/cache/.cache/cargo-xwin/xwin/sdk/include/ucrt' \
        'sys_include_dir=/cache/.cache/cargo-xwin/xwin/crt/include' \
        'crt_dir=/cache/.cache/cargo-xwin/xwin/sdk/lib/ucrt/x86_64' \
        'msvc_lib_dir=/cache/.cache/cargo-xwin/xwin/crt/lib/x86_64' \
        'kernel32_lib_dir=/cache/.cache/cargo-xwin/xwin/sdk/lib/um/x86_64' \
        "cc_dir=/usr/lib/gcc/x86_64-linux-gnu/$(gcc -dumpversion)" \
        'darwin_sdk_dir=' > /opt/msvc-libc.txt

RUN printf '%s\n' \
        '#!/usr/bin/env bash' \
        'set -euo pipefail' \
        'export C_INCLUDE_PATH=/cache/.cache/cargo-xwin/xwin/crt/include:/cache/.cache/cargo-xwin/xwin/sdk/include/ucrt:/cache/.cache/cargo-xwin/xwin/sdk/include/shared:/cache/.cache/cargo-xwin/xwin/sdk/include/um:/cache/.cache/cargo-xwin/xwin/sdk/include/winrt' \
        'export CPLUS_INCLUDE_PATH="$C_INCLUDE_PATH"' \
        'export LIBRARY_PATH=/cache/.cache/cargo-xwin/xwin/crt/lib/x86_64:/cache/.cache/cargo-xwin/xwin/sdk/lib/ucrt/x86_64:/cache/.cache/cargo-xwin/xwin/sdk/lib/um/x86_64' \
        'if [ "${1:-}" = "build" ] && [ -f pkg/translate-c/build.zig ] && ! grep -q "/opt/msvc-libc.txt" pkg/translate-c/build.zig; then' \
        '  sed -i '\''s|} else null,|} else if (options.target.result.os.tag == .windows and options.target.result.abi == .msvc) .{ .cwd_relative = "/opt/msvc-libc.txt" } else null,|'\'' pkg/translate-c/build.zig' \
        'fi' \
        'exec /opt/zig/zig "$@"' \
    > /usr/local/bin/zig \
    && chmod +x /usr/local/bin/zig

RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
    | sh -s -- -y --no-modify-path --profile minimal \
        --default-toolchain "${RUST_VERSION}" \
        --component clippy --component rustfmt \
        --target x86_64-pc-windows-msvc \
    && rustc -vV \
    && rustup target list --installed

# The cargo cache (registry, git deps, cargo-xwin MSVC/Windows SDK) lives in a volume at /cache.
RUN cargo install cargo-xwin --locked --root /usr/local \
    && test -x /usr/local/bin/cargo-xwin

ENV HOME=/cache \
    CARGO_HOME=/cache/cargo \
    ZIG_LIBC=/opt/msvc-libc.txt

RUN mkdir -p /cache

WORKDIR /home/harvey/opencode/packages/desktop
