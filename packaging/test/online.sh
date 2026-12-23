#!/usr/bin/env bash
# online.sh <package .deb> <catalogue made elsewhere .zip>...: on a computer
# with systemd, the installed service gets and keeps a public address.
set -euxo pipefail
package=$1
shift
tools=$(mktemp -d)
release=https://github.com/letsencrypt/pebble/releases/download/v2.10.1
while read -r sum name; do
    curl -fsSL --retry 3 -o "$tools/$name.tar.gz" "$release/$name-linux-amd64.tar.gz"
    echo "$sum  $tools/$name.tar.gz" | sha256sum --check
    tar -xzf "$tools/$name.tar.gz" -C "$tools" --strip-components=3
done <<END
4f2fcb5bca8c85c9cf73ad140fccfc0d2be40bd81ab99879c79b7b8a0b4f70ed pebble
e93a5aa25ecdf3af2f9fbb2de32b0173e64a2eae81002a4ccfe35fa6f4f60b92 pebble-challtestsrv
END
chmod +x "$tools"/pebble*
sudo apt-get install -y "./$package"
if systemctl is-active silene; then exit 1; fi
# Another computer of the network, with a web server of its own.
for image in {public.ecr.aws/docker,mirror.gcr.io}/library/nginx:alpine nginx:alpine; do
    # Each of them refuses those who ask too often.
    if docker pull --quiet "$image"; then break; fi
done
docker tag "$image" nginx-here
docker run --detach --rm --name other nginx-here
other=$(docker inspect --format '{{.NetworkSettings.Networks.bridge.IPAddress}}' other)
sudo python3 packaging/test/online.py "$tools" --other "$other" --from "$@"
# Not --threshold: Ubuntu 22.04 does not know it.
systemd-analyze security silene --no-pager |
    awk -F': ' '/Overall exposure/ { print; ok = $2 > 0 && $2 + 0 <= 3 } END { exit !ok }'
