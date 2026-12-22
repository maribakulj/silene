# Installer Silene

*[In English](en/install.md)*

Silene s'installe comme n'importe quel programme, sans mot de passe d'administrateur sous Windows. Il fonctionne ensuite sans connexion à Internet, sauf pour lire un catalogue qui se trouve ailleurs.

**Aujourd'hui, Silene est une version d'essai.** Une fois installé, suivez [le guide](guide/README.md) pour publier votre catalogue.

## L'avertissement, au premier lancement

Windows et macOS préviennent quand un programme ne porte pas la signature d'un éditeur qu'ils connaissent. Cette signature s'achète et demande des comptes que le projet n'a pas encore ouverts. **L'avertissement est donc normal pour le moment. Mais il a raison sur un point : rien, sur votre écran, ne prouve que le fichier vient bien de nous.**

Avant de passer outre :

1. téléchargez Silene uniquement depuis [la page des versions du projet](https://github.com/maribakulj/silene-r/releases) ;
2. si votre établissement a un service informatique, demandez-lui son accord. Il peut comparer l'empreinte SHA-256 du fichier avec celle que publie cette page.

En cas de doute, attendez la version signée.

## Windows 10 et 11

1. Ouvrez le fichier `silene-…-windows-x64.exe`.
2. Un écran bleu dit « Windows a protégé votre ordinateur ». Cliquez sur **Informations complémentaires**, puis sur **Exécuter quand même**.
3. Cliquez sur **Installer**, puis sur **Terminer**.

Silene s'ouvre dans votre navigateur. Son icône, une fleur rose sur fond vert, se place près de l'horloge. Windows la range parfois derrière la petite flèche **^**. Pour revenir plus tard : menu Démarrer, **Silene**.

## Mac

Il faut macOS 11 ou plus récent. Le même fichier convient à tous les Mac.

1. Ouvrez le fichier `silene-…-macos-universal.dmg`.
2. Glissez **Silene** sur le dossier **Applications**, juste à côté. Cette étape compte : ouvert depuis l'image, Silene ne pourrait pas se mettre à jour.
3. Dans Applications, ouvrez Silene. macOS refuse et ne propose que de fermer.
4. Ouvrez **Réglages Système**, **Confidentialité et sécurité**. Tout en bas, à côté du nom de Silene, cliquez sur **Ouvrir quand même**, puis confirmez.

Silene s'ouvre dans votre navigateur. Son icône, une fleur, se place dans la barre en haut de l'écran, et non dans le Dock.

## Linux

Prenez le fichier qui correspond à votre système, puis ouvrez-le : la logithèque propose de l'installer.

| Votre système | Fichier |
|---|---|
| Debian 12 ou plus récent, Ubuntu 22.04 ou plus récent, Linux Mint | `.deb` |
| Fedora, Red Hat, Rocky, openSUSE | `.rpm` |
| Un autre, ou pas de droits d'administrateur | `.AppImage` |

L'AppImage ne s'installe pas. Rangez-le où vous voulez, faites un clic droit, **Propriétés**, autorisez l'exécution, puis ouvrez-le.

Certains bureaux, dont GNOME, n'affichent pas d'icône près de l'horloge. Ce n'est pas gênant : pour revenir à Silene, ouvrez-le à nouveau. Le bouton **Arrêter Silene** est dans **Entretien**.

## Au quotidien

**La page est protégée.** Elle ne s'ouvre qu'à partir de Silene lui-même. Un marque-page, ou l'adresse copiée dans un autre navigateur, affiche « Cette page est protégée » : ouvrez Silene comme un programme.

**La page ne s'est pas ouverte ?** Silene montre alors un message avec l'adresse et un code. Copiez l'adresse dans votre navigateur, puis donnez le code.

**Fermer la page n'arrête pas Silene.** Pour l'arrêter, choisissez **Quitter Silene** dans le menu de l'icône, ou **Arrêter Silene** dans **Entretien**.

**Démarrer tout seul.** Cliquez sur **Démarrer tout seul** dans la page, ou cochez la case dans le menu de l'icône. Silene démarre alors à l'ouverture de votre session, sans ouvrir le navigateur.

## Mettre à jour

**Pour l'instant**, Silene ne cherche pas les nouvelles versions : le projet n'a pas encore la clé qui permet de les reconnaître. Téléchargez-les vous-même et installez-les comme la première fois ; vos données restent. **Entretien** donne l'adresse. Ce qui suit vaudra dès que cette clé existera.

Silene ne contacte personne sans votre accord. Dans **Entretien**, **Chercher une nouvelle version** pose la question une fois. **Regarder chaque jour** la pose à votre place. Rien ne s'installe tant que vous ne cliquez pas sur **Installer**.

Silene vérifie alors que le fichier vient bien du projet, sauvegarde vos données, se ferme, se remplace et se rouvre.

**Si la nouvelle version ne vous convient pas**, le bouton **Revenir à la version…** remet l'ancienne, avec les données telles qu'elles étaient avant la mise à jour. Ce que vous avez fait depuis est gardé trente jours dans une sauvegarde, dans le dossier des données.

Avec un `.deb`, un `.rpm` ou le Microsoft Store, Silene ne se remplace pas lui-même. Les deux premiers se mettent à jour en installant le nouveau fichier par-dessus l'ancien ; le Store s'en charge seul.

**Si la nouvelle version ne s'ouvre plus du tout** : réinstallez l'ancienne avec son fichier, puis demandez à votre service informatique de remettre la dernière sauvegarde (voir plus bas). Silene en fait une avant chaque mise à jour qu'il installe lui-même. Pour une version que vous installez à la main, il en fait une quand elle change la forme des données ; sinon, l'ancienne les lit telles quelles. Ces sauvegardes s'effacent après trente jours, sauf la dernière.

## Sauvegarder

Le bouton **Faire une sauvegarde** donne un seul fichier `.zip`, avec votre catalogue et vos réponses. Les réglages propres à cet ordinateur (langue, réseau, mises à jour) n'y sont pas. Gardez-le ailleurs que sur cet ordinateur. Il n'est pas chiffré : rangez-le comme un document interne.

## Retirer Silene

| | Le programme | Les données |
|---|---|---|
| Windows | Paramètres, Applications, Silene, **Désinstaller** | la question est posée pendant la désinstallation |
| Mac | mettez Silene à la corbeille | avant cela, dans la page : **Entretien**, **Tout effacer** |
| Linux | la logithèque, ou la suppression du fichier AppImage | avant cela, dans la page : **Entretien**, **Tout effacer** |

Si vous gardez les données, Silene les retrouve le jour où vous le réinstallez. Le logiciel de votre collection n'est jamais touché.

---

## Pour un service informatique

### Où sont les choses

| | Données | Programme |
|---|---|---|
| Windows | `%LOCALAPPDATA%\Silene` | `%LOCALAPPDATA%\Programs\Silene` |
| macOS | `~/Library/Application Support/Silene` | `/Applications/Silene.app` |
| Linux, bureau | `~/.local/share/silene` | `/usr/bin/silene` ou l'AppImage |
| Linux, service | `/var/lib/silene` | `/usr/bin/silene` |

L'application de bureau n'écoute que sur `127.0.0.1`, port 7453, ou un autre port libre s'il est pris. Les journaux sont dans `logs/`, un fichier par jour, gardés quatorze jours sauf autre choix, et de 50 Mo au plus, puis autant pour les seules erreurs ; ils ne contiennent ni adresse, ni chemin, ni code, et peuvent être transmis tels quels.

Réglages : `config.toml` dans le dossier des données, ou `/etc/silene/config.toml` pour le service. [Le modèle commenté](../packaging/config.example.toml) donne chaque réglage et sa variable d'environnement.

Installation silencieuse sous Windows : `silene-…-windows-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`. Désinstallation : `unins000.exe /VERYSILENT`, avec `/ERASEDATA` pour effacer aussi les données.

### Commandes

`silene --help` les liste toutes. Sur un Mac, le programme est `/Applications/Silene.app/Contents/MacOS/silene`.

```sh
silene doctor                 # vérifie l'installation
silene backup copie.zip       # même pendant que Silene fonctionne ; --files ajoute les fichiers envoyés
silene restore copie.zip      # Silene arrêté ; garde trente jours ce qu'il remplace
silene import transfert.zip   # le catalogue d'un autre ordinateur
silene online NOM             # une adresse publique en HTTPS
silene open --print           # une adresse à usage unique, valable 30 minutes
silene uninstall-data         # efface les données
```

Après `restore` ou `import`, ce qui n'était pas public sur cette machine attend une réponse dans la page privée, et le catalogue reste fermé jusque-là. `--publish` donne cette réponse d'avance.

### Sur un serveur Linux

Le même paquet contient un service, éteint à l'installation. Une commande l'allume, obtient le certificat HTTPS et donne l'adresse où continuer :

```sh
sudo silene online catalogue.votre-etablissement.fr
```

[Mettre un serveur en ligne](mettre-en-ligne.md) dit le reste : serveur mandataire existant, certificat de l'établissement, sauvegardes, restauration. `apt remove` garde les données, `apt purge` les efface.

Sans adresse publique, le service ne répond qu'à la machine elle-même. Pour le réseau interne, mettez `address = "0.0.0.0"` dans `/etc/silene/config.toml` et redémarrez-le. Les visiteurs passent alors par son adresse IP, `localhost` ou le nom de la machine, avec ou sans `.local`. Pour tout autre nom, `http://catalogue.musee.lan:7453` par exemple, donnez-le dans `public_url` : Silene ne répond pas sous un nom qu'il ne connaît pas.

### En conteneur

L'image n'est pas encore publiée. [`packaging/Containerfile`](../packaging/Containerfile) la construit à partir du programme déjà compilé. Elle tourne sans droits (utilisateur 65532), en lecture seule si on le demande, et garde ses données dans `/data`. Elle écoute sur le port 7453 : placez devant elle un serveur mandataire HTTPS, donnez son adresse dans `SILENE_PUBLIC_URL` et celle du serveur dans `SILENE_PROXIES`. Le premier code d'entrée est dans `docker logs` ; ensuite, `docker exec CONTENEUR /usr/bin/silene open --print`.
