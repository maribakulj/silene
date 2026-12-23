#!/usr/bin/env bash
# build.sh <folder of the binary> <output folder>
# Makes the .deb, the .rpm and the AppImage of $SILENE_BUILD_VERSION.
set -euo pipefail
export SILENE_BINARIES=${1:?folder of the binary}
out=${2:?output folder}
version=${SILENE_BUILD_VERSION:?}
tools=${TOOLS:-$(mktemp -d)}
app=io.github.maribakulj.silene
mkdir -p "$out" "$tools"

fetch() { # url sha256 file
    [ -f "$tools/$3" ] || curl -fsSL --retry 3 -o "$tools/$3" "$1"
    echo "$2  $tools/$3" | sha256sum --check --quiet
}
fetch https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_x86_64.tar.gz \
    494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15 nfpm.tar.gz
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d runtime

tar -xzf "$tools/nfpm.tar.gz" -C "$tools" nfpm
"$tools/nfpm" package --config packaging/linux/nfpm.yaml --packager deb \
    --target "$out/silene-$version-linux-x64.deb"
"$tools/nfpm" package --config packaging/linux/nfpm.yaml --packager rpm \
    --target "$out/silene-$version-linux-x64.rpm"

# An AppImage is a small program followed by the file system it mounts.
dir=$(mktemp -d)
install -Dm755 "$SILENE_BINARIES/silene" "$dir/usr/bin/silene"
install -Dm644 packaging/linux/$app.metainfo.xml "$dir/usr/share/metainfo/$app.metainfo.xml"
install -Dm644 LICENSE NOTICE -t "$dir/usr/share/doc/silene"
install -m644 packaging/linux/$app.desktop packaging/icons/silene.svg "$dir"
mv "$dir/silene.svg" "$dir/$app.svg"
ln -s $app.svg "$dir/.DirIcon"
ln -s usr/bin/silene "$dir/AppRun"
mksquashfs "$dir" "$tools/image" -root-owned -noappend -quiet -comp zstd -b 1M
cat "$tools/runtime" "$tools/image" >"$out/silene-$version-linux-x64.AppImage"
chmod 755 "$out/silene-$version-linux-x64.AppImage"
rm -rf "$dir" "$tools/image"
