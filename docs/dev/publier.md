# Publier une version

Pour le mainteneur. Rien ici n'est automatique : le workflow [`package.yml`](../../.github/workflows/package.yml) construit et essaie les paquets, une personne les publie.

## Ce qu'il faut ouvrir une fois

### La clé des mises à jour

Silene n'installe que ce que cette clé a signé. Tant qu'elle n'existe pas, il ne cherche aucune version et ne contacte personne : **Entretien** renvoie à la page des versions, à télécharger à la main.

1. Sur votre ordinateur, avec [minisign](https://jedisct1.github.io/minisign/) : `minisign -G -p update.pub -s silene-update.key`. La clé doit être de type **Ed25519**, le seul essayé ; les versions récentes de minisign peuvent en proposer un autre par défaut.
2. Remplacez `packaging/update.pub` par `update.pub`, dans une demande de fusion.
3. Gardez `silene-update.key` et sa phrase secrète hors de GitHub, en deux exemplaires.

**Perdue**, les copies installées ne recevront plus de mise à jour : il faudra les réinstaller à la main. **Volée**, elle permet d'installer n'importe quoi chez les utilisateurs : publiez une version avec une nouvelle clé et prévenez-les. Il n'y a pas de révocation automatique.

### Apple

Il faut le programme développeur (99 USD par an, exonération possible pour un organisme public ou à but non lucratif), un certificat **Developer ID Application**, et une clé App Store Connect pour la notarisation.

Dans GitHub, *Settings, Environments*, créez l'environnement **`release`**. Exigez l'approbation d'un relecteur et limitez-le aux branches ou tags de publication. Mettez-y ces secrets, **jamais au niveau du dépôt**, où n'importe quelle branche poussée pourrait les lire :

| Secret | Contenu |
|---|---|
| `APPLE_CERTIFICATE` | le `.p12` du certificat, en base64 |
| `APPLE_CERTIFICATE_PASSWORD` | son mot de passe |
| `APPLE_IDENTITY` | `Developer ID Application: Nom (ÉQUIPE)` |
| `APPLE_API_KEY` | le `.p8` de la clé App Store Connect, en base64 |
| `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | ses identifiants |

Lancez ensuite *Packages* à la main en cochant **sign**. Sans la case, l'image est signée « ad hoc » et aucun secret n'est lu. **Cette étape n'a jamais tourné**, faute de compte : prévoyez de la corriger la première fois.

### Microsoft Store

Le Store signe lui-même le paquet MSIX. Il faut un compte Partner Center au nom de l'éditeur, puis y réserver le nom Silene. Le Store donne alors trois valeurs à passer à [`msix.ps1`](../../packaging/windows/msix.ps1) : `-Name`, `-Publisher`, `-PublisherName`.

Le paquet demande deux autorisations que Microsoft examine :

- `runFullTrust` : Silene est un programme de bureau, avec un serveur local et une icône ;
- `unvirtualizedResources` : sans elle, Windows cache les données dans le paquet et les efface avec lui, sans poser la question.

Si Microsoft refuse la seconde, retirez-la du manifeste avec `FileSystemWriteVirtualization`, et prévenez dans la page que désinstaller efface les données.

### Installateur Windows

Il n'est pas signé. Le service de signature de Microsoft est ouvert aux organisations de l'Union européenne, pas aux particuliers ; un certificat d'organisation est l'autre voie. Le choix dépend de qui distribue Silene. L'étape `signtool` reste à écrire à ce moment-là, sur `silene.exe`, `silene-desktop.exe`, puis l'installateur.

### Signalement des failles

Dans GitHub, *Settings, Security*, activez **Private vulnerability reporting** : [`SECURITY.md`](../../SECURITY.md) y renvoie.

### Preuve d'origine

Dans GitHub, *Settings*, section *Releases*, activez **Enable release immutability**. GitHub fige alors chaque version publiée et atteste, dans un registre public, de quel commit elle vient et quels fichiers elle contient. Chacun peut le vérifier avec `gh release verify v1.2.3` et `gh release verify-asset v1.2.3 fichier`. Sans ce réglage, rien ne prouve l'origine des paquets, hors la signature des mises à jour. **Pas essayé** : il faut une version publiée.

## Faire une version

1. Changez `version` dans `Cargo.toml`, et `VERSION` et `NEXT` dans `package.yml` : le workflow vérifie que les deux premiers concordent. `NEXT` ne sert qu'à essayer une mise à jour, ses paquets ne se publient pas.
2. Attendez que *CI* et *Packages* soient verts sur ce commit.
3. Lancez *Packages* à la main sur ce commit, avec **sign** si le compte Apple existe. Téléchargez les paquets `linux`, `windows` et `macos`, gardez dans un dossier ceux de la version, et ajoutez-y `SHA256SUMS`, du paquet `sums`. Dans ce dossier, `sha256sum -c SHA256SUMS` doit dire *OK* (ou *Réussi*) pour chacun : ce sont bien les fichiers que GitHub a faits et essayés.
4. Installez vous-même au moins celui de votre système.
5. Ajoutez au dossier la liste des bibliothèques (`sbom`, du workflow *Dependencies*, qui doit être vert lui aussi) et complétez [`CHANGELOG.md`](../../CHANGELOG.md). Décrivez la version, puis signez cette description sur votre ordinateur :

   ```sh
   packaging/update-manifest.py 1.2.3 dossier \
     https://github.com/maribakulj/silene-r/releases/download/v1.2.3 \
     --page https://github.com/maribakulj/silene-r/releases/tag/v1.2.3 \
     --notes-fr "…" --notes-en "…"
   minisign -S -s silene-update.key -m dossier/silene-update.json
   ```

6. Créez la version `v1.2.3` sur GitHub **en brouillon**, joignez-y tout le dossier, `silene-update.json` et `silene-update.json.minisig` compris, puis publiez-la : ensuite, ses fichiers ne changent plus. Les copies installées lisent `releases/latest/download/silene-update.json` : elles voient la version dès qu'elle devient la dernière, et pas tant qu'elle est en brouillon ou en préversion.
7. Depuis une copie de la version précédente, faites la mise à jour, puis le retour en arrière.

**Retirer une version ratée** : supprimez-la sur GitHub, la précédente redevient la dernière. Son numéro ne peut plus servir. Ceux qui l'ont installée reviennent en arrière depuis la page, ou attendent la correction. Silene n'installe jamais une version plus ancienne que la sienne : la correction porte donc un numéro plus grand.

## Changer de port, d'identifiant, de dossier

Ces noms sont chez les utilisateurs, et ne changent plus après la première version : `io.github.maribakulj.silene` (macOS, Linux), l'`AppId` de `silene.iss`, la tâche `SileneAtLogin`, le port 7453, le dossier des données, et l'adresse de `silene-update.json`. **Si le dépôt change de nom, GitHub redirige cette adresse tant qu'aucun dépôt ne reprend l'ancien nom** : n'en recréez jamais un sous ce nom.
