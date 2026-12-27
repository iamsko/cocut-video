FROM rust:1-slim AS build
WORKDIR /src
COPY . .
RUN cargo build --release -p cocut-relay

FROM debian:stable-slim
COPY --from=build /src/target/release/cocut-relay /usr/local/bin/cocut-relay
EXPOSE 7878
CMD ["cocut-relay", "7878"]
