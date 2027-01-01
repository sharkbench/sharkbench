FROM debian:13-slim AS build
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

ARG TARGETARCH
ARG RUL_VERSION=1.3.4
ARG RUL_COMMIT=0ebed66d1b2bbc4b3efffc2ba4ae9a0c1fdf23a2
ARG ENZY_COMMIT=5f9dc4b2e88b38e97715d0452e9b542b1b6866d4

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
    rm -f /tmp/rul.tar.gz; \
    mkdir -p /rul /enzy; \
    curl -fsSL --retry 5 -o /tmp/rul-src.tar.gz \
      "https://github.com/rul-lang/rul/archive/${RUL_COMMIT}.tar.gz"; \
    tar -xzf /tmp/rul-src.tar.gz --strip-components=1 -C /rul; \
    rm -f /tmp/rul-src.tar.gz; \
    curl -fsSL --retry 5 -o /tmp/enzy.tar.gz \
      "https://github.com/creditbird/enzy/archive/${ENZY_COMMIT}.tar.gz"; \
    tar -xzf /tmp/enzy.tar.gz --strip-components=1 -C /enzy; \
    rm -f /tmp/enzy.tar.gz

WORKDIR /app
COPY app.rul ./app.rul
RUN rul link --optimize \
      /rul/stdlib/json_tape.rul \
      /rul/stdlib/http_client.rul \
      /enzy/src/wire/enzy_wire.rul \
      /enzy/src/reactor/enzy_reactor.rul \
      /app/app.rul \
      -o /app/app.rl --entry app::main && \
    rul build -O /app/app.rl -o /app/server && \
    chmod 0755 /app/server

FROM scratch
COPY --from=build /app/server /server
EXPOSE 5001
ENTRYPOINT ["/server"]
