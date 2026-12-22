#!/bin/sh
# Downloads the official schemas that some tests read, and checks each one:
#   sh tools/schemas/fetch.sh DIR
#   SILENE_SCHEMAS=DIR cargo test -p silene-formats -- --ignored are_valid is_valid
# Import addresses are rewritten to the copies, so that validation is offline.
set -eu
dir=${1:?a folder for the schemas}
mkdir -p "$dir"
cd "$dir"
get() { # name sha256 address
    curl -sSfL --retry 3 -A "Silene tests" -o "$1" "$3"
    echo "$2  $1" | sha256sum -c -
}
get ead.xsd 0f5f7fab729477fe8f8374ec6bba6a6b07d280aa266814cde306318f524b06f1 https://www.loc.gov/ead/ead.xsd
get xlink.xsd f1f5bb6003165cdd8f6c1fcc32f8fd1f965e1681010f3b9806d9460bcffa8a3c https://www.loc.gov/standards/mets/xlink.xsd
get xml.xsd 0ed94db44402526e7a683424d0bd4b65e5bc50e65d9b9a762b11b30bae06d0c8 https://www.w3.org/2001/03/xml.xsd
get oai_dc.xsd 7383d21bca49c1186627e820a5da7ec209febfc5b4295fada39720ad0cebee9a https://www.openarchives.org/OAI/2.0/oai_dc.xsd
get simpledc20021212.xsd e9542e0cd08b59ad3ad994f50226dd7e6707792327b08f46eaa6250dd728d3aa https://dublincore.org/schemas/xmls/simpledc20021212.xsd
get iiif_3_0.json 43e95a838320afb0ccc57562dfe2270fb7edc2b5ec2a447056e15fcc91e1f9b9 https://raw.githubusercontent.com/IIIF/presentation-validator/main/schema/iiif_3_0.json
sed -i 's|schemaLocation="http[^"]*/\([^"/]*\.xsd\)"|schemaLocation="\1"|' ./*.xsd
