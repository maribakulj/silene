# Mettre un serveur en ligne

*[In English](en/going-online.md)*

Pour la personne qui a une machine Linux et un nom, et rien d'autre. Celle qui prépare le catalogue a [sa propre page](guide/en-ligne.md).

Il faut :

- une machine Linux avec systemd, toujours allumée : Debian 12, Ubuntu 22.04, Fedora, Rocky 9, openSUSE Leap 16, ou plus récent, sur processeur x86-64 ;
- un nom, par exemple `catalogue.votre-musee.fr`, qui mène à cette machine ;
- les ports 80 et 443 ouverts vers elle.

Silene n'ouvre jamais un port, un pare-feu ou un tunnel lui-même. S'il en manque un, il le dit.

## Deux commandes

Installez le paquet :

| Système | Commande |
|---|---|
| Debian, Ubuntu | `sudo apt install ./silene-…-linux-x64.deb` |
| Fedora, Rocky, Red Hat | `sudo dnf install ./silene-…-linux-x64.rpm` |
| openSUSE | `sudo zypper install --allow-unsigned-rpm ./silene-…-linux-x64.rpm` |

Puis :

```sh
sudo silene online catalogue.votre-musee.fr
```

Silene démarre son service, vérifie le nom et les ports, montre les conditions de l'autorité qui délivre les certificats (Let's Encrypt), attend votre accord, obtient le certificat et affiche une adresse à usage unique, valable 30 minutes. Ouvrez-la : tout le reste se fait dans le navigateur, y compris reprendre un catalogue préparé ailleurs. Pour une autre adresse d'entrée : `sudo silene open --print`.

Si vous préférez tout faire dans le navigateur, démarrez le service seul :

```sh
sudo systemctl enable --now silene
sudo silene open --print
```

L'adresse affichée est alors `http://127.0.0.1:7453`, visible de cette machine seulement. Depuis votre ordinateur, passez par SSH : `ssh -L 7453:127.0.0.1:7453 vous@la-machine`.

### Garder l'accès

L'accès ouvert par cette adresse dure douze heures, et s'arrête quand Silene redémarre. La personne qui tient le catalogue n'a pas à redemander un code chaque jour : une fois entrée, elle choisit **Garder l'accès sur ce navigateur**, dans **Entretien**. Il dure alors 90 jours après chaque visite, même si Silene redémarre. La même page montre les navigateurs qui ont gardé l'accès, avec leur dernière visite, et permet de le retirer à l'un d'eux ou à tous.

## Quand le nom ou les ports ne vont pas

```sh
sudo silene online catalogue.votre-musee.fr --check    # vérifie, ne change rien
sudo silene online catalogue.votre-musee.fr --letter   # la demande au service informatique
sudo silene online                                     # où en est l'adresse
```

La lettre dit quoi ouvrir, vers quelle machine et pourquoi.

| Ce que dit Silene | Ce qu'il faut faire |
|---|---|
| Le nom est inconnu, ou mène ailleurs | corriger l'enregistrement DNS. Un changement peut mettre des heures à se voir partout |
| Un autre programme utilise le port 80 ou 443 | un serveur web est déjà là : voir plus bas |
| Le port est fermé, vu de l'extérieur | ouvrir le port dans le pare-feu, ou le rediriger vers cette machine |
| La machine n'a pas pu se joindre elle-même | ce n'est qu'un doute : certains réseaux l'interdisent. Vous pouvez continuer |
| Le propriétaire de ce nom n'autorise pas cette autorité | ajouter l'autorité à l'enregistrement CAA du domaine, ou prendre le certificat de l'établissement |
| L'autorité ne donne pas de certificat pour ce nom | vérifier le nom ; s'il est juste, prendre le certificat de l'établissement |
| Trop de certificats demandés pour ce nom | attendre quelques heures ; rien d'autre ne sert |

Silene demande le certificat directement. Une machine qui ne sort sur Internet que par un serveur mandataire obligatoire ne peut pas l'obtenir ainsi : utilisez un certificat de l'établissement.

## Un serveur web est déjà là

Laissez-lui HTTPS, et faites-lui transmettre le nom à Silene. Dans `/etc/silene/config.toml` :

```toml
public_url = "https://catalogue.votre-musee.fr"
```

Puis `sudo systemctl restart silene`. Avec nginx :

```nginx
location / {
    proxy_pass http://127.0.0.1:7453;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    client_max_body_size 4g;
}
```

Si ce serveur est sur une autre machine, donnez aussi `address`, l'adresse où Silene écoute, et `proxies`, celle du serveur web : sans elle, tous les visiteurs paraîtraient n'en faire qu'un, et partageraient la même limite de requêtes.

## Le certificat de l'établissement

```sh
sudo silene online catalogue.votre-musee.fr --certificate chaine.pem --key cle.pem
```

La chaîne commence par le certificat du site, suivi de ceux de son autorité. La clé ne doit pas avoir de mot de passe. Silene refuse un certificat fait pour un autre nom, terminé, ou dont la clé ne correspond pas, et garde alors celui qui est en place. La même commande donne le suivant, sans redémarrage : l'outil qui le renouvelle peut la lancer. Silene ne le renouvelle pas lui-même.

Une autorité interne qui parle le protocole ACME convient aussi : voir `[online]` dans `/etc/silene/config.toml`.

## Ce que Silene fait ensuite tout seul

- **Le certificat** est renouvelé aux deux tiers de sa durée. En cas d'échec, l'ancien reste en place, Silene réessaie et le dit dans la page et dans `sudo silene online`.
- **Un arrêt brutal** : le service repart en deux secondes, avec le même certificat.
- **Une sauvegarde par jour**, dans `/var/lib/silene/backups` ; les sept dernières sont gardées. Elles ne contiennent ni les fichiers que l'on a envoyés, ni les aperçus de photographies, ni les mots de passe des sources, ni le certificat.

**Ces sauvegardes sont sur la même machine : elles disparaissent avec elle.** Faites copier ce dossier ailleurs par l'outil de sauvegarde de l'établissement. Le service n'a le droit d'écrire que dans `/var/lib/silene`. Elles ne sont pas chiffrées. Avant de reprendre un autre catalogue ou de remettre une sauvegarde, Silene garde une copie de ce qui est remplacé (`silene-before-restore-…`), fichiers envoyés compris s'ils le sont aussi. Il l'efface après trente jours.

`sudo silene doctor` vérifie l'ensemble : l'état, l'adresse publique, la dernière sauvegarde.

## Remettre une sauvegarde

```sh
sudo systemctl stop silene
sudo silene restore /var/lib/silene/backups/silene-daily-….zip
sudo systemctl start silene
```

Si la sauvegarde rendait public quelque chose qui ne l'est plus, le site reste fermé jusqu'à votre réponse : ouvrez l'administration, qui en donne la liste. Pour répondre d'avance : `sudo silene restore … --publish`. Une seule question reste posée malgré cela : quelles notices étaient cachées, si le catalogue remplacé est trop abîmé pour le dire. Les réglages de la machine ne viennent jamais d'une sauvegarde.

La commande est lancée par root, mais c'est le service, sous son propre compte, qui touche à son dossier.

Ce que la sauvegarde remplace est gardé trente jours dans le même dossier. Le certificat et l'adresse restent en place. Sur une machine neuve : installez le paquet, restaurez, puis `sudo silene online` avec le nom. Les mots de passe des sources sont à saisir à nouveau, et les fichiers envoyés sont à redonner au prochain changement ; en attendant, ce qui était publié le reste. Pour une sauvegarde qui les contient : `sudo silene backup copie.zip --files`.

## Reprendre un catalogue préparé sur un autre ordinateur

Dans le navigateur, **Reprendre un catalogue préparé ailleurs**. Ou, service arrêté, `sudo silene import transfert.zip`. Le fichier vient de Windows, de macOS ou de Linux.

Rien n'est public avant votre accord : l'administration montre ce qui le deviendrait, source par source. `--publish` donne cet accord d'avance. Une source lue dans un fichier ou un dossier de l'autre ordinateur garde ses notices, mais ne se met plus à jour : envoyez le fichier, ou indiquez un dossier du serveur. Les réglages propres à l'autre ordinateur, comme son adresse et son port, ne suivent pas.

## Un dossier où un logiciel dépose ses exports

Un logiciel de gestion peut déposer chaque nuit un export sur le serveur, et Silene le relit seul. L'administration ne lit de la machine que les dossiers nommés dans `/etc/silene/config.toml`, en haut du fichier, avant la première ligne entre crochets :

```toml
folders = ["/srv/export"]
```

Puis `sudo systemctl restart silene`. Le service doit pouvoir lire le dossier et ses fichiers ; il n'y écrit rien. Il ne voit pas `/home`. Si tout le monde ne peut pas lire le dossier, `sudo systemctl edit silene` donne au service le groupe qui le peut :

```ini
[Service]
SupplementaryGroups=ce-groupe
```

## Retirer l'adresse

```sh
sudo silene online --off
```

Le site n'est plus servi à cette adresse, et la clé est effacée. Le catalogue reste.

## Surveiller

Silene peut donner ses mesures (requêtes, délais, lectures, notices publiées, refusées ou illisibles) à un outil comme Prometheus : `metrics = "127.0.0.1:9464"` et `metrics_key_file = "/run/credentials/silene.service/metrics"` dans `/etc/silene/config.toml`, puis `sudo systemctl restart silene`. Elles sont à `http://127.0.0.1:9464/metrics`, pour qui envoie la clé (`Authorization: Bearer …`), et jamais à l'adresse publique. Avant cela, créez la clé, que seul root peut lire et que systemd remet au service :

```sh
openssl rand -hex 32 | sudo install -m 600 /dev/stdin /etc/silene/metrics.key
sudo mkdir -p /etc/systemd/system/silene.service.d
printf '[Service]\nLoadCredential=metrics:/etc/silene/metrics.key\n' | sudo tee /etc/systemd/system/silene.service.d/metrics.conf
sudo systemctl daemon-reload
```

## Ce que voit l'extérieur

Sur les ports 80 et 443, le public atteint les pages publiques et l'interface de données. L'administration demande une session ouverte par un code à usage unique, ou un navigateur qui a gardé l'accès. Le port 80 ne sert qu'à prouver le nom et à renvoyer vers HTTPS. Le service n'est pas root : il a le droit d'ouvrir ces deux ports et d'écrire dans son dossier, rien d'autre.

Le nom du site figure dans les registres publics de certificats : c'est ainsi que fonctionnent toutes ces autorités.
