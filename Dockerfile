# docker build -t zebra-rs:dev .

#----------------
FROM ubuntu:24.04 AS build
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential pkg-config curl ca-certificates git make \
        protobuf-compiler libpam0g-dev bison xxd libncurses-dev \
    && rm -rf /var/lib/apt/lists/*

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH

WORKDIR /src
COPY . .

RUN cargo build --release --jobs 1 -p zebra-rs -p vtyctl -p vtyhelper

RUN make -C vty

#----------------
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
        iproute2 iputils-ping tcpdump ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /src/target/release/zebra-rs  /usr/bin/zebra-rs
COPY --from=build /src/target/release/vtyctl    /usr/bin/vtyctl
COPY --from=build /src/target/release/vtyhelper /usr/bin/vtyhelper
COPY --from=build /src/vty/vty                  /usr/bin/vty

COPY --from=build /src/zebra-rs/yang/ /usr/share/zebra-rs/yang/

RUN mkdir -p /etc/zebra-rs && touch /etc/zebra-rs/zebra-rs.conf

ENTRYPOINT ["/usr/bin/zebra-rs"]
