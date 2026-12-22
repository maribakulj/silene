<?php
// Fills a fresh ResourceSpace by its own functions, and prints the key of the
// user that reads: one who sees more than the public does. With "later", makes
// the changes of later.sh.
$suppress_headers = true;
include_once getenv('SITE') . '/include/boot.php';
include_once getenv('SITE') . '/include/api_functions.php';
include_once getenv('SITE') . '/include/image_processing.php';
const ADMINISTRATORS = 3, PHOTO = 1, TITLE = 8, CREDIT = 10, DATE = 12;
function access(int $resource, int $access): void {
    ps_query('UPDATE resource SET access = ? WHERE ref = ?', ['i', $access, 'i', $resource]);
}
if (($argv[1] ?? '') === 'later') {
    setup_user(get_user(ps_value("SELECT ref AS value FROM user WHERE username = 'admin'", [], 0)));
    $errors = [];
    [$one, $two, $three] = ps_array('SELECT ref AS value FROM resource WHERE ref > 0 ORDER BY ref LIMIT 3');
    update_field($one, TITLE, getenv('CHANGED'), $errors);
    access($two, 2);
    delete_resource($three);
    exit($errors ? 1 : 0);
}
check_db_structs();
$admin = new_user('admin', ADMINISTRATORS);
setup_user(get_user($admin));
$canary = getenv('CANARY');
$open = ['access' => 0, 'archive' => 0];
$made = [getenv('ONE') => $open, getenv('TWO') => $open, getenv('THREE') => $open,
    "$canary confidential" => ['access' => 2, 'archive' => 0],
    "$canary pending" => ['access' => 0, 'archive' => -1]];
$n = 0;
foreach ($made as $title => $state) {
    $n++;
    $resource = create_resource(PHOTO, $state['archive'], $admin);
    $errors = [];
    update_field($resource, TITLE, $title, $errors);
    update_field($resource, CREDIT, "Martin$n, Anne", $errors);
    update_field($resource, DATE, "190$n-05-01", $errors);
    access($resource, $state['access']);
    if ($errors) { fwrite(STDERR, join("\n", $errors)); exit(1); }
}
new_user('silene', ADMINISTRATORS);
ps_query('UPDATE user SET approved = 1');
echo "\n", get_api_key('silene');
