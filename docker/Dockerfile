# Image from a prebuilt glibc Linux binary: CI uses the release asset (.github/workflows/release-linux-*.yaml), locally see run-docker in taskfile.yaml
FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
COPY vidmerger /vidmerger
ENTRYPOINT ["./vidmerger", "/data"]
