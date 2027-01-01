FROM debian:13-slim AS build
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

ARG TARGETARCH
ARG RUL_VERSION=1.3.4
RUN set -eu; \
    case "${TARGETARCH:-$(dpkg --print-architecture)}" in \
      amd64) arch=x86_64;  sha=38ebddd0d3cfab4b96dbc16ce88bf26d1566a155478fa0858fdcfced67cf7428 ;; \
      arm64) arch=aarch64; sha=bff14966e3907c985a280f05fbabb21222f3393fb6a163739d9c79c500bafd99 ;; \
      *) echo "Unsupported architecture" >&2; exit 1 ;; \
    esac; \
    curl -fsSL --retry 5 -o /tmp/rul.tar.gz \
      "https://github.com/rul-lang/rul/releases/download/v${RUL_VERSION}/rul-linux-${arch}.tar.gz"; \
    echo "${sha}  /tmp/rul.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/rul.tar.gz -C /usr/local/bin rul; \
    rm -f /tmp/rul.tar.gz

WORKDIR /app
COPY main.rul ./main.rul
RUN rul build -O --target-cpu native main.rul -o /app/benchmark && \
    chmod 0755 /app/benchmark

FROM scratch
COPY --from=build /app/benchmark /benchmark
ENTRYPOINT ["/benchmark"]
