FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/*
COPY --chmod=0555 nextapi /usr/local/bin/nextapi
USER 65532:65532
RUN nextapi version
ENTRYPOINT ["/usr/local/bin/nextapi"]
CMD ["serve"]
