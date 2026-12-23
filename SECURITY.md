# Signaler une faille

*[English below](#reporting-a-vulnerability).*

**N'ouvrez pas de ticket public pour une faille.** Sur la page du dépôt, onglet *Security*, choisissez *Report a vulnerability* : seuls les mainteneurs vous lisent.

Dites la version (**Entretien**, *Mises à jour*, ou `silene --version`), le système, ce qu'il faut faire pour voir le défaut, et ce qu'une personne pourrait en tirer. N'envoyez aucune notice réservée ni aucun mot de passe : un exemple inventé suffit. Laissez-nous le temps de corriger avant d'en parler.

Est une faille, en particulier, **tout moyen de lire une information que l'institution n'a pas approuvée** : par la page publique, l'API, un export, OAI-PMH, une sauvegarde sans l'accord de la personne, un journal ou un message d'erreur, et même un simple décompte.

Ne le sont pas : ce que peut faire une personne qui a déjà le compte de Silene sur l'ordinateur, et les défauts du logiciel que Silene lit, à signaler à son éditeur.

Aucune version n'est encore publiée : les corrections vont dans la branche en cours. Le délai de réponse n'est pas garanti.

## Ce que Silene garantit, et comment c'est vérifié

- Il n'écrit jamais dans le logiciel qu'il lit.
- Il n'interroge que les adresses choisies par la personne qui l'administre, les référentiels qu'elle a autorisés, le service de certificats si elle met le catalogue en ligne, et l'adresse des mises à jour.
- Rien n'est public sans approbation. Des mots témoins sont cachés dans les données d'essai, puis cherchés dans toutes les réponses et tous les fichiers.
- L'administration s'ouvre avec un code qui sert une fois, dans les trente minutes, puis pendant douze heures au plus. **Sur un serveur**, la personne entrée peut garder l'accès sur son navigateur, 90 jours après chaque visite. Silene n'en écrit que l'empreinte, hors des sauvegardes et du journal ; **Entretien** les montre et les retire, un par un ou tous. Sur un ordinateur personnel, aucun navigateur ne garde d'accès.
- Les dépendances sont verrouillées dans `Cargo.lock` et comparées aux failles connues à chaque changement. Une exception est écrite dans [`deny.toml`](deny.toml), avec sa raison.

Une [relecture de sécurité](docs/essais/r13-securite-2026-12-22.md) a été faite pendant le développement. **Aucun audit indépendant n'a eu lieu.**

# Reporting a vulnerability

**Do not open a public issue for a vulnerability.** On the page of the repository, *Security* tab, choose *Report a vulnerability*: only the maintainers can read you.

Give the version (**Maintenance**, *Updates*, or `silene --version`), the system, the steps that show the defect, and what somebody could get from it. Send no withheld record and no password: an invented example is enough. Leave us time to correct it before you speak of it.

**Any way to read something the institution has not approved is a vulnerability**: through the public page, the API, an export, OAI-PMH, a backup made without the person's agreement, a log, an error message, or a mere count.

The administration opens with a code that works once, within thirty minutes, and then for twelve hours at most. **On a server**, whoever came in can keep the access on their browser, for 90 days after each visit. Silene only writes its fingerprint, outside backups and the log; **Maintenance** lists them and takes them away, one by one or all at once. On a personal computer, no browser keeps an access.

What a person who already has Silene's account on the computer can do is not one. Defects of the software Silene reads go to its publisher.

No version is published yet: corrections go to the branch under way. No delay is guaranteed, and there has been no independent audit.
