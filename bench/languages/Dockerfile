# The compilers that bench/languages/run.py compares. Only this step uses the network.
FROM rust:1.100.0-trixie
RUN echo 'Acquire::http::Dl-Limit "2500";' > /etc/apt/apt.conf.d/90slow \
 && apt-get update && apt-get install -y --no-install-recommends clang-19 lld-19 python3 \
 && ln -s clang-19 /usr/bin/clang && ln -s ld.lld-19 /usr/bin/ld.lld && rm -rf /var/lib/apt/lists/*
ARG BLOOD=0.0.30
RUN mkdir /opt/blood /tmp/get && cd /tmp/get \
 && curl -fsSL --limit-rate 2500k --remote-name-all https://github.com/anomalyco/blood/releases/download/v$BLOOD/blood-$BLOOD-linux-x86_64.tar.gz \
    https://github.com/anomalyco/blood/releases/download/v$BLOOD/SHA256SUMS.txt \
 && grep "  blood-$BLOOD-linux-x86_64.tar.gz$" SHA256SUMS.txt | sha256sum -c \
 && tar -xzf blood-$BLOOD-linux-x86_64.tar.gz -C /opt/blood && rm -rf /tmp/get
ENV PATH=/opt/blood:$PATH
# A release, or any state of it: --build-arg KOOB="--rev COMMIT".
ARG KOOB="--tag v0.1.11"
RUN CARGO_BUILD_JOBS=8 nice -n 19 cargo install -q --locked --root /opt/koob --git https://github.com/alaarab/koob $KOOB koob
ENV PATH=/opt/koob/bin:$PATH
COPY suite /bench/suite
RUN cargo fetch --manifest-path /bench/suite/Cargo.toml
COPY languages /bench/languages
# The home is the only folder that programs may write to, and it is gone with the container.
ENV HOME=/work XDG_CACHE_HOME=/work/cache CARGO_NET_OFFLINE=true PYTHONDONTWRITEBYTECODE=1
WORKDIR /work
ENTRYPOINT ["python3", "-I", "/bench/languages/run.py"]
