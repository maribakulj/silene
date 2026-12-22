<?php
// Fills a fresh Providence through its own model, and creates an account that
// can only search.
require_once(getenv('CA') . '/setup.php');

function made($model, bool $done) {
    if (!$done) {
        fwrite(STDERR, get_class($model) . ': ' . join('; ', $model->getErrors()) . "\n");
        exit(1);
    }
    return $model;
}

$locale = ca_locales::getDefaultCataloguingLocaleID();
$canary = getenv('CANARY');
$first = null;
foreach (['Silene visible 1' => 1, 'Silene visible 2' => 1, 'Silene visible 3' => 1, $canary => 0] as $title => $access) {
    $object = new ca_objects();
    $object->set(['type_id' => 'document', 'idno' => "Q-$title", 'access' => $access, 'status' => 0, 'locale_id' => $locale]);
    made($object, (bool)$object->insert());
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
