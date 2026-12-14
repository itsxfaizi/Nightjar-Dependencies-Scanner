# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
#
# R04 production image: pinned Debian build stage -> distroless cc-debian13
# non-root runtime. Build context is the repository root; .dockerignore
# allowlists only Cargo sources, the vendored lockfile and license notices.
# Build with scripts/container_build.sh.

ARG RUST_IMAGE="rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
ARG RUNTIME_IMAGE="gcr.io/distroless/cc-debian13:nonroot@sha256:c1d567fe26771fdc8e105374fd74518b8c0b0835854e50002155f8bf0c5b3136"

FROM ${RUST_IMAGE} AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY container/vendor ./vendor
COPY LICENSE ./LICENSE
COPY THIRD_PARTY_NOTICES.md THIRD_PARTY_NOTICES.csv ./
COPY container/licenses/third-party ./container/licenses/third-party
RUN cargo build --offline --locked --release \
    --config 'source.crates-io.replace-with="vendored-sources"' \
    --config 'source.vendored-sources.directory="/src/vendor"' \
    -p nightjar-service

FROM ${RUNTIME_IMAGE}
COPY --from=build /src/target/release/nightjar-service /usr/local/bin/nightjar-service
COPY --from=build /src/LICENSE /usr/local/share/licenses/nightjar/LICENSE
COPY --from=build /src/THIRD_PARTY_NOTICES.md /usr/local/share/licenses/nightjar/THIRD_PARTY_NOTICES.md
COPY --from=build /src/THIRD_PARTY_NOTICES.csv /usr/local/share/licenses/nightjar/THIRD_PARTY_NOTICES.csv
COPY --from=build /src/container/licenses/third-party /usr/share/licenses/nightjar/third-party
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
ENV NIGHTJAR_BIND_ADDR=0.0.0.0:3000
EXPOSE 3000
USER 65534:65534
ENTRYPOINT ["/usr/local/bin/nightjar-service"]