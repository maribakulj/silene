#!/usr/bin/env bash
# koha.sh VERSION TAG IMAGE: Koha's own testing containers (koha-testing-docker),
# at the pinned revisions below, on the release TAG. Hidden: a record
# suppressed at the public catalogue. The sample records of the containers
# stay beside ours: only our set is read.
source "$(dirname "$0")/common.sh"
VERSION="$1" TAG="$2" IMAGE="$3"
URL="http://127.0.0.1:8080"
[ "$(id -u)" != 0 ] || { say "Koha's containers refuse root"; exit 2; }

at() { # REPOSITORY COMMIT FOLDER
    git init -q "$3"
    git -C "$3" fetch -q --depth 1 "$1" "$2"
    git -C "$3" checkout -q FETCH_HEAD
}
at https://gitlab.com/koha-community/koha-testing-docker.git 7eb2fcdf1f09e4ff1e78a0367f115ef4377a28c9 "$WORK/ktd"
at https://gitlab.com/koha-community/koha-misc4dev.git b216e7de97bc801658b92f3f5496487a5297ce6b "$WORK/misc4dev"
git clone -q --depth 1 --branch "$TAG" https://github.com/Koha-Community/Koha.git "$WORK/koha"
grep -q "\$VERSION = \"$VERSION" "$WORK/koha/Koha.pm"

cp -R "$WORK/ktd/files/templates" "$WORK/templates"
cp "$WORK/ktd/env/defaults.env" "$WORK/templates/defaults.env"
grep -v -E '^(KOHA_IMAGE|KOHA_MARC_FLAVOUR|SYNC_REPO|LOCAL_USER_ID|SKIP_L10N|SKIP_CYPRESS_CHOWN)=' \
    "$WORK/ktd/env/defaults.env" >"$WORK/ktd/.env"
printf '%s\n' "KOHA_IMAGE=$IMAGE" KOHA_MARC_FLAVOUR=unimarc "SYNC_REPO=$WORK/koha" \
    "LOCAL_USER_ID=$(id -u)" SKIP_L10N=yes SKIP_CYPRESS_CHOWN=yes >>"$WORK/ktd/.env"
cat >"$WORK/pinned.yml" <<YAML
services:
  koha:
    volumes:
      - $WORK/ktd/files/run.sh:/kohadevbox/run.sh:ro
      - $WORK/templates:/kohadevbox/templates:ro
      - $WORK/misc4dev:/kohadevbox/misc4dev
      - $WORK/seed:/silene:ro
YAML

mkdir -p "$WORK/seed"
{
    echo '<collection xmlns="http://www.loc.gov/MARC21/slim">'
    n=0
    for title in "$ONE" "$TWO" "$THREE" "$CANARY"; do
        n=$((n + 1))
        hidden=0; [ "$title" != "$CANARY" ] || hidden=1
        cat <<XML
<record><leader>00000nam a2200000   450 </leader>
<datafield tag="100" ind1=" " ind2=" "><subfield code="a">20260101d190$n    m  y0frey50      ba</subfield></datafield>
<datafield tag="101" ind1="0" ind2=" "><subfield code="a">fre</subfield></datafield>
<datafield tag="200" ind1="1" ind2=" "><subfield code="a">$title</subfield><subfield code="f">Anne Martin$n</subfield></datafield>
<datafield tag="210" ind1=" " ind2=" "><subfield code="a">Paris</subfield><subfield code="d">190$n</subfield></datafield>
<datafield tag="371" ind1="1" ind2=" "><subfield code="a">Droits Q.$n</subfield></datafield>
<datafield tag="700" ind1=" " ind2="1"><subfield code="a">Martin$n</subfield><subfield code="b">Anne</subfield><subfield code="4">070</subfield></datafield>
<datafield tag="942" ind1=" " ind2=" "><subfield code="n">$hidden</subfield></datafield>
<datafield tag="977" ind1=" " ind2=" "><subfield code="a">silene</subfield></datafield>
</record>
XML
    done
    echo '</collection>'
} >"$WORK/seed/records.xml"
cat >"$WORK/seed/seed.sql" <<'SQL'
INSERT INTO systempreferences (variable, value) VALUES
  ('OAI-PMH', '1'), ('OAI-PMH:archiveID', 'q.example.org'), ('OAI-PMH:MaxCount', '2'),
  ('OAI-PMH:AutoUpdateSets', '1'), ('OpacSuppression', '1'), ('OpacPublic', '1')
ON DUPLICATE KEY UPDATE value = VALUES(value);
-- A new UNIMARC installation has no field to suppress a record with.
INSERT INTO marc_subfield_structure
  (frameworkcode, tagfield, tagsubfield, liblibrarian, libopac, kohafield, tab, hidden)
SELECT '', '942', 'n', 'Suppress in OPAC', 'Suppress in OPAC', 'biblio.opac_suppressed', 9, 0
FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM marc_subfield_structure
  WHERE frameworkcode = '' AND tagfield = '942' AND tagsubfield = 'n');
UPDATE marc_subfield_structure SET kohafield = 'biblio.opac_suppressed'
WHERE frameworkcode = '' AND tagfield = '942' AND tagsubfield = 'n';
INSERT INTO oai_sets (spec, name) VALUES ('silene', 'Silene');
INSERT INTO oai_sets_mappings (set_id, rule_order, rule_operator, marcfield, marcsubfield, operator, marcvalue)
SELECT id, 1, NULL, '977', 'a', 'equal', 'silene' FROM oai_sets WHERE spec = 'silene';
SQL
cat >"$WORK/seed/seed.sh" <<'SH'
set -euo pipefail
KOHA=/kohadevbox/koha
koha-mysql kohadev </silene/seed.sql
echo flush_all >/dev/tcp/memcached/11211
koha-shell kohadev -c "perl $KOHA/misc/migration_tools/bulkmarcimport.pl -b -m MARCXML --file /silene/records.xml"
koha-shell kohadev -c "perl $KOHA/misc/migration_tools/build_oai_sets.pl -r -v"
echo flush_all >/dev/tcp/memcached/11211
service apache2 restart
service koha-common restart
SH
{
    # koha-shell cuts arguments at their spaces.
    echo "my ( \$one, \$two, \$three, \$changed ) = ( '$ONE', '$TWO', '$THREE', '$CHANGED' );"
    cat <<'PERL'
use Modern::Perl;
use Koha::Script;
use Koha::Biblios;
use C4::Biblio qw( ModBiblio DelBiblio );
sub change {
    my ( $title, $tag, $code, $value ) = @_;
    my $biblio = Koha::Biblios->search( { title => $title } )->next or die "no $title";
    my $record = $biblio->metadata->record;
    $record->field($tag)->update( $code => $value );
    ModBiblio( $record, $biblio->biblionumber, $biblio->frameworkcode );
}
change( $one, '200', 'a', $changed );
change( $two, '942', 'n', 1 );
my $gone  = Koha::Biblios->search( { title => $three } )->next or die "no $three";
my $error = DelBiblio( $gone->biblionumber );
die $error if $error;
PERL
} >"$WORK/seed/later.pl"

compose() { docker compose -p silene-koha -f "$WORK/ktd/docker-compose-light.yml" -f "$WORK/pinned.yml" "$@"; }
compose up -d
for _ in $(seq 1 180); do
    ! compose exec -T koha test -e /ktd_ready 2>/dev/null || break
    sleep 10
done
compose exec -T koha test -e /ktd_ready || { compose logs --tail 80 >&2; exit 1; }
compose exec -T koha bash /silene/seed.sh >&2
wait_for "$URL/cgi-bin/koha/oai.pl?verb=Identify" 180
later WORK URL CHANGED compose say shows <<'SH'
compose exec -T koha koha-shell kohadev -c "perl /silene/later.pl" >&2
shows "$URL/cgi-bin/koha/oai.pl?verb=ListRecords&metadataPrefix=marcxml&set=silene" "$CHANGED"
SH
tell "SILENE_Q_URL=$URL/" SILENE_Q_SET=silene
