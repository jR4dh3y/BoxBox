# =============================================================================
# BoxBox - Unified Multi-Stage Dockerfile
# =============================================================================
# This Dockerfile builds both frontend and backend into a single container.
# Frontend is compiled to static files and embedded in the Go binary via go:embed.
#
# Build: docker build -t boxbox .
# Run:   docker run -p 8080:8080 -v /your/files:/media/files boxbox
# =============================================================================

# -----------------------------------------------------------------------------
# Stage 1: Build Frontend with Bun
# Static assets are architecture-independent, so this stage always runs on the
# builder's native platform instead of emulating the target arch.
# -----------------------------------------------------------------------------
FROM --platform=$BUILDPLATFORM oven/bun:1-alpine@sha256:da816670775f4c2b4e990b6b1847cf5540dcdc721a42033dd331ce7a88ba6a3b AS frontend-builder

WORKDIR /app

# Install dependencies first (layer caching optimization)
COPY frontend/package.json frontend/bun.lock ./
RUN bun install --frozen-lockfile

# Copy source and build
COPY frontend/ ./
RUN bun run build

# -----------------------------------------------------------------------------
# Stage 2: Build Backend with Go (embeds frontend assets)
# CGO_ENABLED=0 lets us cross-compile natively for the target arch via
# TARGETARCH instead of running the whole toolchain under QEMU.
# -----------------------------------------------------------------------------
FROM --platform=$BUILDPLATFORM golang:1.27-alpine@sha256:70bd7ddea8b6cbe5d6943cde279d6b67feb10cc924fb9100d1d8757c1575b280 AS backend-builder

ARG TARGETARCH
WORKDIR /app

# Install build dependencies
RUN apk add --no-cache git

# Download Go dependencies first (layer caching optimization)
COPY backend/go.mod backend/go.sum ./
RUN go mod download

# Copy backend source
COPY backend/ ./

# Copy frontend build into static/dist for embedding via go:embed
COPY --from=frontend-builder /app/build ./internal/static/dist/

# Build the binary with embedded static files
# CGO_ENABLED=0 for static binary, ldflags for smaller size and the About version.
# Declared here so a new version does not invalidate the layers above.
ARG BOXBOX_VERSION=dev
RUN CGO_ENABLED=0 GOOS=linux GOARCH=${TARGETARCH} go build \
    -ldflags="-w -s -X github.com/jR4dh3y/BoxBox/backend/internal/buildinfo.Version=${BOXBOX_VERSION}" \
    -o /out/ \
    ./cmd/server ./cmd/docker-storage

# -----------------------------------------------------------------------------
# Stage 3: Minimal Production Runtime
# -----------------------------------------------------------------------------
FROM alpine:3.24@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf AS runtime

WORKDIR /app

# Install runtime dependencies
# - ca-certificates: HTTPS support
# - tzdata: Timezone support
# - ffmpeg and prlimit (util-linux-misc): bounded video share thumbnails
# - setpriv: drop from the root entrypoint to the runtime PUID/PGID
RUN apk add --no-cache ca-certificates tzdata ffmpeg util-linux-misc setpriv

# Copy binary from builder
COPY --from=backend-builder /out/server /app/server
COPY --from=backend-builder /out/docker-storage /usr/local/bin/docker-storage

# Copy default config
COPY backend/config.yaml /app/config.yaml

# The entrypoint starts as root so it can repair /data and /tmp/boxbox for a
# custom PUID/PGID, then drops to that identity before starting the server.
COPY docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN chmod 0755 /usr/local/bin/docker-entrypoint.sh

# Create writable runtime directories owned by the unprivileged runtime user.
RUN addgroup -g 10001 boxbox \
    && adduser -D -H -u 10001 -G boxbox boxbox \
    && mkdir -p /data /tmp/boxbox \
    && chown -R boxbox:boxbox /data /tmp/boxbox \
    && chmod 0700 /tmp/boxbox

# Root needs no supplementary groups: the entrypoint uses capabilities to
# chown. Dropping them keeps the unprivileged server from inheriting groups
# such as disk or wheel, while Docker's group_add groups still pass through.
RUN awk -F: 'BEGIN { OFS = ":" } { count = split($4, members, ","); kept = ""; for (i = 1; i <= count; i++) { if (members[i] != "root" && members[i] != "") { kept = kept (kept == "" ? "" : ",") members[i] } } $4 = kept; print }' /etc/group > /etc/group.new \
    && mv /etc/group.new /etc/group

# Store upload chunk temp files on a dedicated writable path
ENV TMPDIR=/tmp/boxbox

# Expose the server port (unprivileged; map any host port to this)
EXPOSE 8080

# Health check (busybox wget ships with alpine)
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD wget -qO- http://localhost:8080/health | grep -q 'ok' || exit 1

# The entrypoint needs root to fix volume ownership and then drops to PUID/PGID.
# NAS mode keeps root because its supervisor needs SETUID/SETGID. The first
# ENTRYPOINT argument must stay the server binary: the script asks it for the
# init mode and data directory before starting it.
ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh", "/app/server"]

FROM runtime AS public-demo
COPY website/public/media/posters/ /app/samples/Posters/
COPY website/public/media/coast/*.jpg /app/samples/Coast/
ENV GOMEMLIMIT=300MiB GOMAXPROCS=2
USER boxbox:boxbox
ENTRYPOINT ["/app/server", "--public-demo"]

FROM runtime AS production
