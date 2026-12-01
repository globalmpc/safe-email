ARG GUEST_PLATFORM=linux/amd64
FROM --platform=$GUEST_PLATFORM debian:bookworm-slim AS guest-build
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
RUN apt-get update && apt-get install -y --no-install-recommends \
    busybox-static cpio kmod poppler-utils python3 util-linux
RUN kernel_package="$(apt-cache depends linux-image-amd64 | awk '/Depends: linux-image-[0-9]/{print $2; exit}')" \
    && work="$(mktemp -d)" \
    && chmod 0755 "$work" \
    && (cd "$work" && apt-get download "$kernel_package" \
        && dpkg-deb --extract "${kernel_package}"_*.deb unpacked \
        && cp unpacked/boot/vmlinuz-* /boot/ \
        && cp -a "$(find unpacked -type d -path '*/lib/modules' -print -quit)" /usr/lib/) \
    && depmod "$(basename /boot/vmlinuz-* | sed 's/^vmlinuz-//')" \
    && rm -r "$work" /var/lib/apt/lists
COPY guest/init guest/extract.py /
RUN chmod 0755 /init && mkdir /artifacts \
    && cp /boot/vmlinuz-* /artifacts/kernel \
    && kernel_version="$(basename /boot/vmlinuz-*)" && kernel_version="${kernel_version#vmlinuz-}" \
    && { find bin sbin lib lib64 usr etc dev proc sys tmp init extract.py \
            -path usr/lib/modules -prune -o \
            \( -path dev -o -path proc -o -path sys -o -path tmp \) -prune -print0 -o -print0; \
         find usr/lib/modules \( -type d -o -name 'modules.*' \) -print0; \
         for driver in virtio_pci virtio_blk; do \
             modprobe -S "$kernel_version" --show-depends "$driver" \
                 | awk '$1 == "insmod" {sub(/^\//, "", $2); sub(/^lib\//, "usr/lib/", $2); printf "%s%c", $2, 0}'; \
         done; \
       } | cpio --null -o --format=newc | gzip -1 > /artifacts/initramfs.gz

FROM --platform=$GUEST_PLATFORM scratch AS guest
COPY --from=guest-build /artifacts/ /

FROM rust:slim-bookworm AS host-build
WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --locked --release --workspace

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends qemu-system-x86 ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd -g 1000 collector && useradd -u 1000 -g collector -d /home/node collector \
    && install -d -m 0700 -o collector -g collector /home/node /home/node/.safe-email /data /review
ENV HOME=/home/node
WORKDIR /app
COPY --from=guest-build /artifacts/ ./target/guest/
COPY --from=host-build /source/target/release/safe-email /source/target/release/safe-email-gate /usr/local/bin/
USER collector
ENTRYPOINT ["safe-email"]
CMD ["watch"]

FROM guest-build AS demo-fixtures
RUN apt-get update && apt-get install -y --no-install-recommends zip
COPY tests/fixtures/demo-message.py /tmp/demo-message.py
RUN mkdir -p /fixtures \
    && python3 /tmp/demo-message.py pdf > /fixtures/invoice.eml \
    && python3 /tmp/demo-message.py zip > /fixtures/encrypted.eml

FROM runtime AS demo
COPY --from=demo-fixtures /fixtures /fixtures
CMD ["demo"]

FROM runtime AS watcher
