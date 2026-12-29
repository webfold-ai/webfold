# Supply reviewed, digest-pinned compatible images; never pull a floating default.
ARG BUILD_IMAGE
ARG RUNTIME_IMAGE
FROM ${BUILD_IMAGE} AS build
# Build context must be the original Webfold repository root.
WORKDIR /repo
COPY src/dataset/markup.rs src/dataset/markup.rs
COPY crates/webfold-seo/src/seo.rs crates/webfold-seo/src/seo.rs
COPY crates/webfold-seo/src/seo_rules/a11y/html.rs crates/webfold-seo/src/seo_rules/a11y/html.rs
COPY crates/webfold-seo/src/seo_rules/a11y/aria.rs crates/webfold-seo/src/seo_rules/a11y/aria.rs
COPY crates/webfold-seo/src/seo_rules/a11y/names.rs crates/webfold-seo/src/seo_rules/a11y/names.rs
COPY crates/webfold-seo/src/seo_rules/a11y/rules.rs crates/webfold-seo/src/seo_rules/a11y/rules.rs
COPY src/crates/webfold-read-api/ src/crates/webfold-read-api/
WORKDIR /repo/src/crates/webfold-read-api
RUN cargo fetch --locked --target x86_64-unknown-linux-gnu && cargo build --release --locked --offline --target x86_64-unknown-linux-gnu
FROM ${RUNTIME_IMAGE}
COPY --from=build /repo/src/crates/webfold-read-api/target/x86_64-unknown-linux-gnu/release/webfold-read-api /usr/local/bin/webfold-read-api
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/webfold-read-api"]
