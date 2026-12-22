# ADR 0002 : interroger un moteur de recherche sans le copier

Statut : **accepté** le 22 décembre 2026.

## Contexte

Silene lit une source, garde ce que ses règles laissent publier, et répond depuis cette copie. Une institution qui tient déjà un index Elasticsearch, OpenSearch ou Solr peut préférer qu'il soit interrogé à chaque visite : rien à recopier, et une fiche changée se voit aussitôt.

Le danger est connu de l'ancien Silene. Filtrer les fiches après coup ne suffit pas : le nombre de résultats, les facettes et la recherche elle-même parlent de ce qui n'est pas montré.

## Décision

C'est une option d'expert, `options.direct` d'une source, tenue par `silene_sources::direct`.

- **Les règles vont dans chaque question.** Chaque valeur que le moteur connaît pour la visibilité, la collection ou le type passe par la politique elle-même, et la question ne garde que celles qui sont permises. Une valeur inconnue est donc cachée. Ces valeurs sont relues toutes les cinq minutes.
- **Une source dont les règles ne tiennent pas dans une question est refusée** (`not_searchable`) : aucune colonne ne dit ce qui est public, deux le disent, ou la colonne n'a pas de valeur exacte.
- **On ne cherche et on ne compte que dans les champs approuvés.** Un mot d'une note interne ne trouve rien.
- **Chaque fiche passe ensuite la politique**, comme toute autre.
- **La source se cherche seule**, par son nom. Ses résultats ne se mêlent pas à ceux de la copie : ni les comptes ni l'ordre ne se comparent.

## Ce qu'une source directe n'offre pas

La récolte OAI-PMH, les exports complets, les suggestions, les pages des personnes et des lieux, les arborescences, les extraits où les mots sont surlignés, Linked Art, RDF et EAD. Les liens d'une fiche vers une autre ne sont pas montrés, ni leur adresse ni leur nom, car rien ne dit si l'autre est publique. Une facette ne compte qu'une colonne, et une colonne qui réunit plusieurs valeurs dans une même case n'en a pas. Les années ne se cherchent que dans une colonne de nombres ou de dates.

## Conséquences

Un identifiant qui ne peut pas figurer tel quel dans une adresse y est écrit en hexadécimal, pour être relu sans table (`names::direct_id`). **Si la source est copiée plus tard, l'adresse de ces fiches change.** Un identifiant de plus de cent octets n'est pas publié.

Passer une source copiée en interrogation directe retire sa copie à la lecture suivante, et les moissonneurs apprennent que ses fiches ont disparu.

## Preuve

`tests/qualification.rs` remplit un vrai moteur de 240 fiches construites, dont des fiches cachées, exclues ou liées à un lecteur, et compare chaque réponse à celle calculée à part : totaux, facettes, tris, pages, recherches hostiles et adresses de chaque fiche.
