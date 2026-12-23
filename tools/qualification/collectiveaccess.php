<?php
// Fills a fresh Providence through its own model, and creates an account that
// can only search. With "later", makes the changes of later.sh.
require_once(getenv('CA') . '/setup.php');

function made($model, bool $done) {
    if (!$done) {
        fwrite(STDERR, get_class($model) . ': ' . join('; ', $model->getErrors()) . "\n");
        exit(1);
    }
    return $model;
}

function numbered(string $number) {
    $object = ca_objects::findAsInstance(['idno' => $number]);
    return $object ?: throw new Exception("no $number");
}

$locale = ca_locales::getDefaultCataloguingLocaleID();
$canary = getenv('CANARY');
if (($argv[1] ?? '') === 'later') {
    $object = numbered('Q.1');
    made($object, (bool)$object->replaceLabel(['name' => getenv('CHANGED')], $locale, null, true));
    $object = numbered('Q.2');
    $object->set('access', 0);
    made($object, (bool)$object->update());
    $object = numbered('Q.3');
    made($object, (bool)$object->delete(true));
    exit;
}
$people = (new ca_lists())->getItemIDFromList('entity_types', 'individual');
// A word of the institution's own, that no profile of the software has.
$parent = ca_relationship_types::find(['table_num' => 59, 'parent_id' => null], ['returnAs' => 'firstId']);
$word = new ca_relationship_types();
$word->set(['type_code' => 'peintre', 'table_num' => 59, 'parent_id' => $parent, 'rank' => 1, 'is_default' => 0]);
made($word, (bool)$word->insert());
made($word, (bool)$word->addLabel(['typename' => 'a pour peintre', 'typename_reverse' => 'a peint'], $locale, null, true));
// One collection for all to see, one for its people; the public objects are in both.
$kind = (new ca_lists())->getDefaultItemID('collection_types');
$sets = [];
foreach (['Open' => 1, "$canary set" => 0] as $name => $access) {
    $set = new ca_collections();
    $set->set(['type_id' => $kind, 'idno' => "C.$access", 'access' => $access, 'locale_id' => $locale]);
    made($set, (bool)$set->insert());
    made($set, (bool)$set->addLabel(['name' => $name], $locale, null, true));
    $sets[] = $set->getPrimaryKey();
}
$within = ca_relationship_types::find(['table_num' => (new ca_objects_x_collections())->tableNum(),
    'type_code' => 'part_of'], ['returnAs' => 'firstId']);
$first = null;
$n = 0;
foreach ([getenv('ONE') => 1, getenv('TWO') => 1, getenv('THREE') => 1, $canary => 0] as $title => $access) {
    $object = new ca_objects();
    $object->set(['type_id' => 'document', 'idno' => 'Q.' . ++$n, 'access' => $access, 'status' => 0, 'locale_id' => $locale]);
    made($object, (bool)$object->insert());
    $person = new ca_entities();
    $person->set(['type_id' => $people, 'idno' => "P.$n", 'access' => $access, 'locale_id' => $locale]);
    made($person, (bool)$person->insert());
    made($person, (bool)$person->addLabel(['forename' => 'Anne', 'surname' => "Martin$n", 'displayname' => "Martin$n, Anne"],
        $locale, null, true));
    made($object, (bool)$object->addRelationship('ca_entities', $person->getPrimaryKey(), $n === 1 ? 'peintre' : 'author'));
    foreach ($sets as $set) {
        made($object, (bool)$object->addRelationship('ca_collections', $set, $within));
    }
    $object->addAttribute(['dates_value' => "190$n", 'locale_id' => $locale], 'date');
    $object->addAttribute(['credit_line' => "Droits Q.$n", 'locale_id' => $locale], 'credit_line');
    made($object, (bool)$object->addLabel(['name' => $title], $locale, null, true));
    $object->addAttribute(['internal_notes' => "$canary note", 'locale_id' => $locale], 'internal_notes');
    made($object, (bool)$object->update());
    $first ??= $object;
}
$hidden = $object->getPrimaryKey();
made($first, (bool)$first->addRelationship('ca_objects', $hidden, 'related'));

$role = new ca_user_roles();
$role->set(['name' => 'Silene', 'code' => 'silene', 'description' => 'Reads']);
made($role, (bool)$role->insert());
$role->setRoleActions(['can_use_graphql_services', 'can_search_ca_objects', 'can_search_ca_collections']);
made($role, (bool)$role->update());
$user = new ca_users();
$user->set(['user_name' => 'silene', 'password' => 'Silene-q-1', 'email' => 'q2@example.org',
    'fname' => 'S', 'lname' => 'Q', 'active' => 1, 'userclass' => 0]);
made($user, (bool)$user->insert());
$user->addRoles(['silene']);
