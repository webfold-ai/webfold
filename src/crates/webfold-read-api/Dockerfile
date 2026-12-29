# Supply reviewed, digest-pinned compatible images; never pull a floating default.
ARG BUILD_IMAGE
ARG RUNTIME_IMAGE
FROM ${BUILD_IMAGE} AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fetch --locked --target x86_64-unknown-linux-gnu && cargo build --release --locked --offline --target x86_64-unknown-linux-gnu
FROM ${RUNTIME_IMAGE}
COPY --from=build /src/target/x86_64-unknown-linux-gnu/release/webfold-read-api /usr/local/bin/webfold-read-api
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/webfold-read-api"]
