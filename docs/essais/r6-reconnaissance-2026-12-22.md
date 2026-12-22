# Essai R6 : reconnaissance de catalogues réels, 22 décembre 2026

Que se passe-t-il quand une institution tape l'adresse de son catalogue ? 189 adresses publiques ont été soumises à la détection de Silene, sans compte, avec 24 requêtes au plus par adresse.

**Silene lit directement 18 catalogues sur 189 (10 %).** Il indique une marche à suivre pour 32 autres : un compte à créer, une mise à jour ou une demande au fournisseur. Il nomme le logiciel de 35 autres sans pouvoir le lire. Le premier obstacle est la protection contre les robots, qui arrête 41 adresses au total.

## Les adresses

| Métier | Adresses |
|---|---|
| Archives | 52 |
| Musées | 52 |
| Bibliothèques | 45 |
| Dépôts et bibliothèques numériques | 29 |
| Photothèques | 11 |

Elles viennent de Wikidata (110), des annuaires de Koha, AtoM et Omeka, des références de Ligeo, et de listes d'utilisateurs et de démonstrations. Pour 122 d'entre elles, la source nomme aussi le logiciel, ce qui permet de vérifier la réponse. Cet échantillon n'est pas représentatif : les annuaires favorisent les logiciels libres, et beaucoup de leurs adresses sont anciennes.

## Résultat par métier

| Métier | Lu | Compte à créer | Version à mettre à jour | Logiciel fermé reconnu | Logiciel reconnu, rien à lire | Protection contre les robots | Accès refusé | Site injoignable | Site déplacé | Rien trouvé |
|---|---|---|---|---|---|---|---|---|---|---|
| Bibliothèques (45) | 0 | 0 | 2 | 11 | 15 | 4 | 2 | 7 | 0 | 4 |
| Archives (52) | 2 | 0 | 0 | 2 | 8 | 25 | 2 | 12 | 1 | 0 |
| Musées (52) | 5 | 2 | 0 | 14 | 4 | 2 | 1 | 6 | 0 | 18 |
| Photothèques (11) | 1 | 1 | 0 | 0 | 1 | 0 | 0 | 4 | 0 | 4 |
| Dépôts (29) | 10 | 0 | 0 | 0 | 7 | 2 | 1 | 5 | 2 | 2 |
| **Total (189)** | **18** | **3** | **2** | **27** | **35** | **33** | **6** | **34** | **3** | **28** |

Chaque adresse est comptée une fois. Les 35 logiciels reconnus sans rien à lire comprennent 8 sites protégés contre les robots, d'où le total de 41. Les autres ont pour la plupart une interface d'échange éteinte ou placée à une autre adresse.

Les 18 catalogues lus :

| Logiciel | Catalogues |
|---|---|
| Omeka S | 5 |
| museum-digital | 3 |
| CollectionSpace | 2 |
| DSpace | 2 |
| Omeka Classic | 2 |
| AtoM | 1 |
| ArchivesSpace | 1 |
| CONTENTdm | 1 |
| Piwigo | 1 |

## Le logiciel est-il bien nommé ?

Les adresses ont été séparées en deux moitiés. La moitié paire a servi à régler la détection. La moitié impaire a été mesurée une première fois avant tout réglage fait sur elle : **c'est le seul chiffre qui dise ce qui attend une adresse inconnue.**

| Mesure | Logiciel connu d'avance | Bien nommé | Caché par une protection |
|---|---|---|---|
| Moitié impaire, première mesure | 60 | 30 (50 %) | 13 |
| Toutes, mesure finale après réglages | 122 | 68 (56 %) | 26 |

Dans la mesure finale, 14 autres adresses étaient injoignables. Aucun logiciel n'a été pris pour un autre, dans la limite des 122 adresses vérifiables.

| Logiciel | Bien nommé | Remarque |
|---|---|---|
| PMB | 9 sur 9 | |
| Primo | 6 sur 7 | |
| MuseumPlus | 6 sur 7 | |
| Omeka S | 6 sur 9 | |
| DSpace | 5 sur 9 | |
| AtoM | 8 sur 16 | protections contre les robots |
| Koha | 8 sur 17 | idem |
| Omeka Classic | 5 sur 10 | |
| ArchivesSpace | 2 sur 8 | |
| Ligeo | 1 sur 14 | 13 sites protégés |

Les logiciels vus trois fois au plus ne sont pas listés. Les réponses complètes sont dans `tools/recognition/results.tsv`.

## Ce que cela change

- **La protection contre les robots est le premier obstacle, surtout pour les archives** (25 adresses sur 52). Silene s'arrête après trois refus et ne cherche pas à passer. Il faut que l'institution, ou son hébergeur, autorise l'adresse du serveur. Une fois Silene installé chez elle, le problème peut disparaître.
- **Aucun catalogue de bibliothèque n'est lu sans démarche.** PMB est toujours reconnu, mais ce qu'il publie s'active dans son administration. Sur les 8 Koha reconnus, 4 sont protégés contre les robots, 2 ont une version qui ne garantit pas que les notices masquées le restent, 1 a son interface éteinte et 1 n'a pas répondu.
- **Pour les musées, 18 sites sur 52 ne montrent rien de reconnaissable** : pages faites sur mesure. Le fichier exporté reste la voie sûre.

## Limites

- La mesure part d'un centre de données, à travers un mandataire. Certains sites refusent ce type d'adresse et répondraient à un ordinateur de bureau.
- Ce mandataire n'accepte que HTTPS : les adresses notées en `http://` ont été demandées en `https://`. Une partie des sites injoignables vient de là.
- Une seule mesure finale, un seul jour. Un site lent ou en panne ce jour-là compte comme injoignable.
- « Lu » veut dire que quelques notices ont été lues et comprises, pas que le catalogue entier l'a été.
- La marque de la page d'accueil de CollectiveAccess a été ajoutée après cette mesure.

## Refaire la mesure

`cargo run --release --example recognition -- tools/recognition/addresses.tsv tools/recognition/results.tsv`

La mesure envoie environ 1 700 requêtes, 9 par adresse en moyenne.
