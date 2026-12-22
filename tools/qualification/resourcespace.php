<?php
// Fills a fresh ResourceSpace by its own functions, and prints the key of the
// user that reads: one who sees more than the public does.
$suppress_headers = true;
include_once getenv('SITE') . '/include/boot.php';
include_once getenv('SITE') . '/include/api_functions.php';
include_once getenv('SITE') . '/include/image_processing.php';
check_db_structs();
const ADMINISTRATORS = 3, PHOTO = 1, TITLE = 8;
$admin = new_user('admin', ADMINISTRATORS);
setup_user(get_user($admin));
$canary = getenv('CANARY');
$open = ['access' => 0, 'archive' => 0];
$made = ['Silene visible 1' => $open, 'Silene visible 2' => $open, 'Silene visible 3' => $open,
    "$canary confidential" => ['access' => 2, 'archive' => 0],
    "$canary pending" => ['access' => 0, 'archive' => -1]];
foreach ($made as $title => $state) {
    $resource = create_resource(PHOTO, $state['archive'], $admin);
    $errors = [];
    update_field($resource, TITLE, $title, $errors);
    ps_query('UPDATE resource SET access = ? WHERE ref = ?', ['i', $state['access'], 'i', $resource]);
    if ($errors) { fwrite(STDERR, join("\n", $errors)); exit(1); }
}
new_user('silene', ADMINISTRATORS);
ps_query('UPDATE user SET approved = 1');
echo "\n", get_api_key('silene');
