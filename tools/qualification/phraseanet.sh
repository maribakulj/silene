#!/usr/bin/env bash
# phraseanet.sh VERSION: the compose project of the software's own repository,
# with the images its authors publish for this version. Hidden: a photograph
# of a collection that Silene's user may not see.
source "$(dirname "$0")/common.sh"
VERSION="$1"
URL="http://127.0.0.1:8082"
SITE="$WORK/phraseanet"
git clone -q --depth 1 --branch "$VERSION" https://github.com/alchemy-fr/Phraseanet.git "$SITE"
cat >"$SITE/silene.env" <<ENV
PHRASEANET_DOCKER_TAG=$VERSION
PHRASEANET_HOSTNAME=127.0.0.1
PHRASEANET_API_SSL=false
ENV
cat >"$WORK/seed.yml" <<YAML
services:
  phraseanet:
    volumes:
      - $WORK/seed:/silene
YAML

mkdir -p "$WORK/seed"
# Written to by the user of the container.
chmod 777 "$WORK/seed"
cat >"$WORK/seed/common.php" <<'PHP'
<?php
require '/var/alchemy/Phraseanet/lib/autoload.php';
error_reporting(E_ERROR);
$app = new Alchemy\Phrasea\CLI('q');
$app->boot();
$databox = $app->findDataboxById(1);
$bases = [];
foreach ($databox->get_collections() as $c) { $bases[$c->get_name()] = $c; }
function set($record, array $values): void {
    $fields = $record->getDatabox()->get_meta_structure();
    $out = [];
    foreach ($values as $name => $value) {
        $field = $fields->get_element_by_name($name);
        $out[] = ['meta_struct_id' => $field->get_id(), 'meta_id' => null, 'value' => $value];
    }
    $record->set_metadatas($out);
}
PHP
cat >"$WORK/seed/seed.php" <<'PHP'
<?php
require __DIR__ . '/common.php';
$repository = $app['repo.users'];
$session = new Alchemy\Phrasea\Model\Entities\LazaretSession();
$app['orm.em']->persist($session);
$ids = [];
foreach (array_slice($argv, 1) as $i => $title) {
    $n = $i + 1;
    $path = "/tmp/silene-$n.png";
    $image = imagecreatetruecolor(64, 64);
    imagefill($image, 0, 0, imagecolorallocate($image, 50 * $n, 60, 90));
    imagepng($image, $path);
    $base = $bases[$n === 4 ? 'Private' : 'Public'];
    $file = new Alchemy\Phrasea\Border\File($app, $app['mediavorus']->guess($path), $base, "q$n.png");
    $made = null;
    $app['border-manager']->process($session, $file, function ($element) use (&$made) {
        $made = $element;
    }, Alchemy\Phrasea\Border\Manager::FORCE_RECORD);
    set($made, ['Title' => $title, 'Creator' => "Martin$n, Anne", 'Date' => "190$n",
        'Identifier' => "Q.$n", 'Rights' => "Droits Q.$n"]);
    $ids[] = $made->getRecordId();
}
file_put_contents('/silene/ids.json', json_encode($ids));
$user = $app['manipulator.user']->createUser('silene', bin2hex(random_bytes(16)), 'silene@example.org');
$rights = $app->getAclForUser($user);
$rights->give_access_to_sbas([1]);
$rights->give_access_to_base([$bases['Public']->get_base_id()]);
$made = $app['manipulator.api-application']->create('Silene',
    Alchemy\Phrasea\Model\Entities\ApiApplication::DESKTOP_TYPE, 'Silene', 'http://example.org', $user);
$account = $app['manipulator.api-account']->create($made, $user,
    Alchemy\Phrasea\ControllerProvider\Api\V1::VERSION);
$token = $app['manipulator.api-oauth-token']->create($account)->getOauthToken();
file_put_contents('/silene/token', $token);
PHP
cat >"$WORK/seed/later.php" <<'PHP'
<?php
require __DIR__ . '/common.php';
[$one, $two, $three] = json_decode(file_get_contents('/silene/ids.json'));
set($databox->get_record($one), ['Title' => $argv[1]]);
$databox->get_record($two)->move_to_collection($bases['Private']);
$databox->get_record($three)->delete();
PHP

PROFILES=(--profile app --profile setup --profile gateway-classic --profile db
    --profile elasticsearch --profile rabbitmq --profile redis --profile redis-session
    --profile worker)
compose() {
    docker compose -p silene-phraseanet --project-directory "$SITE" \
        --env-file "$SITE/.env" --env-file "$SITE/silene.env" "${PROFILES[@]}" \
        -f "$SITE/docker-compose.yml" -f "$SITE/docker-compose.datastores.yml" \
        -f "$WORK/seed.yml" "$@"
}
inside() { compose exec -T phraseanet runuser app -c "$1" >&2; }
# Whole, in place of the one before: its own workers follow later.
index() { inside "bin/console searchengine:index --populate --temporary"; }
search() { curl -fsS -H "Authorization: OAuth $TOKEN" "$URL/api/v1/records/search/?query="; }
# finds NUMBER TITLE: its index only shows what it took a moment later.
finds() {
    for _ in $(seq 1 60); do
        ! search | jq -e --argjson n "$1" '.response.total_results == $n' >/dev/null ||
            ! search | grep -qF "$2" || return 0
        sleep 1
    done
    search | head -c 2000 >&2
    compose exec -T db sh -c 'mysql -uroot -p"$MYSQL_ROOT_PASSWORD" -e "
        SELECT record_id, coll_id, type FROM db_databox1.record;
        SELECT * FROM ab_master.bas; SELECT base_id, usr_id, actif FROM ab_master.basusr"' >&2
    compose exec -T phraseanet curl -s "http://elasticsearch:9200/_search?size=2" | head -c 3000 >&2
    return 1
}

compose up -d >&2
installed() {
    [ "$(docker inspect -f '{{.State.Status}} {{.State.ExitCode}}' silene-phraseanet-setup-1)" = "exited 0" ]
}
for _ in $(seq 1 120); do ! installed || break; sleep 5; done
installed || { compose ps -a >&2; compose logs --tail 60 setup db >&2; exit 1; }
wait_for "$URL/login/"
# A record is announced in these queues. Phraseanet's workers declare them when
# they start, later than its pages answer: one that is read is there and bound.
read_queues() {
    local queues
    queues="$(compose exec -T rabbitmq rabbitmqctl -q list_queues --no-table-headers name consumers)" || return 1
    for name in subdefCreation writeMetadatas mainQueue populateIndex deleteRecord; do
        awk -v name="$name" '$1 == name && $2 > 0 { found = 1 } END { exit !found }' <<<"$queues" || return 1
    done
}
for _ in $(seq 1 60); do ! read_queues 2>/dev/null || break; sleep 2; done
read_queues || { say "no worker reads its queues"; compose logs --tail 60 worker rabbitmq >&2; exit 1; }
inside "php /silene/seed.php '$ONE' '$TWO' '$THREE' '$CANARY'"
index
TOKEN="$(cat "$WORK/seed/token")"
finds 3 "$ONE"
later WORK SITE URL TOKEN CHANGED PROFILES compose inside index search finds <<'SH'
inside "php /silene/later.php '$CHANGED'"
index
finds 1 "$CHANGED"
SH
tell "SILENE_Q_URL=$URL/" "SILENE_Q_KEY=$TOKEN"
