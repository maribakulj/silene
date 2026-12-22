# Ce que Silene ne fait pas, ou n'a pas prouvé

Une seule page pour ce qu'il faut savoir avant de s'y fier. Les mesures sont dans les [rapports d'essai](essais/), l'état des travaux dans [avancement.md](avancement.md).

## Ce qu'il ne fait pas

- **Il ne lit pas n'importe quel catalogue par sa seule adresse.** Sur 189 catalogues réels, 18 se lisaient sans démarche. Le plus souvent, l'établissement ouvre d'abord une interface ou exporte un fichier ; Silene dit comment pour chaque logiciel qu'il reconnaît.
- **Il ne contourne aucune protection contre les robots.** L'établissement doit autoriser Silene lui-même.
- **Il n'écrit jamais dans le logiciel lu.** Une erreur se corrige à la source.
- Il n'a ni comptes de lecteurs, ni prêts, ni réservations.
- Un ordinateur éteint ne montre rien : pour un catalogue ouvert à tous en permanence, il faut un serveur ([mettre en ligne](mettre-en-ligne.md)).
- Une source interrogée à chaque visite, sans copie, n'est offerte ni à la moisson ni à l'export, et ses noms n'ont pas de liens vers les référentiels. Si une nouvelle information y dit un jour qui peut voir une notice, Silene ne s'en aperçoit pas : il faut revoir ses réglages. Une source lue, elle, s'arrête et le demande.

## Ce qui prend du temps

- Une notice supprimée ou masquée disparaît à la lecture suivante, six heures par défaut, quand le logiciel l'annonce. **Certains ne l'annoncent pas** : c'est alors dans la journée. La [liste](certification.md) le dit pour chacun. Pour la retirer tout de suite, cachez-la dans Silene ([Cacher une notice](guide/apres.md)) : elle quitte aussitôt tout ce qui est public et n'y revient que si vous le demandez. Elle reste dans votre logiciel, et mille notices au plus par catalogue se cachent ainsi une à une.
- **Une notice que vous avez cachée et qui change de numéro** dans votre logiciel est retenue à la lecture complète. Si le logiciel n'annonce pas l'ancien numéro comme supprimé, elle peut paraître sous le nouveau jusqu'à cette lecture : un jour au plus.
- Une image dont l'autorisation de publication prend fin, quand la source le dit, est retirée à la lecture complète suivante : dans la journée. Si la source ne répond plus, elle reste jusqu'à ce que le catalogue se ferme. Une source que vous avez choisi de ne lire qu'à la demande la garde jusqu'à ce que vous la relisiez.
- Un moissonneur qui a déjà pris une notice en garde une copie. Silene lui annonce la suppression ; il ne peut pas l'imposer.

## Ce qui se trompe parfois

- **Les colonnes d'un tableau** sont bien proposées huit fois sur dix. Chacune est montrée avec ses valeurs : c'est à vous de regarder avant de publier.
- **Les dates écrites en toutes lettres** : une fausse sur 156 lues, et une sur huit laissée sans interprétation. Le texte d'origine est toujours montré.
- **Le nom d'une collection cachée** peut paraître sur une notice publique, quand le fichier l'écrit en toutes lettres sans dire qu'elle est cachée : colonne « Collection » d'un tableau, Dublin Core, certains LIDO et MODS. Si c'est votre cas, ne cochez pas cette information. Avec un logiciel de la liste, Silene suit ce que dit le logiciel : un ensemble qu'il cache n'est pas nommé.
- **Les liens proposés vers les référentiels** sont bons au premier rang neuf fois sur dix pour les personnes, moins souvent pour les lieux et les sujets. Aucun n'est posé sans votre accord. Les mesures portent sur des notices allemandes, américaines et françaises ; les noms propres à un petit établissement donneront moins bien.

## Ce qui n'a pas été vérifié

- Aucun établissement ne s'en est encore servi, et aucune personne extérieure n'a essayé de l'installer seule.
- Aucun audit de sécurité indépendant.
- Aucun lecteur d'écran essayé ; les contrôles automatiques d'accessibilité passent.
- macOS 26 sur puce Apple.
- Les logiciels qui ne sont pas dans la [liste des essais](certification.md), et ceux de la liste avec les réglages particuliers d'un établissement.
- Au-delà de 250 000 notices.
- Les correspondances LIDO et les libellés français n'ont pas été relus par un documentaliste.
- Les paquets ne sont signés ni par Apple ni par Microsoft : le système affiche un avertissement à l'installation.
