# Avancement vers la V1

Ce que chaque lot de [plan.md](plan.md) a prouvé, ce qui reste, et les arbitrages pris en route. Mis à jour à chaque intégration.

## Lots

| Lot | État |
|---|---|
| R0 Preuves | fait ([rapport](essais/r0-2026-12-22.md)) |
| R1 Produit vide installable | en cours |
| R2 Modèle, dates, politique | modèle, dates et politique écrits et testés ; reste la mesure sur un échantillon de dates annoté |
| R3 LIDO, CRM, Linked Art, vocabulaires | en cours |
| R4 Magasin, recherche, API | en cours |
| R5 à R13 | à faire |

## Arbitrages

| Date | Décision | Raison |
|---|---|---|
| 2026-12-22 | Les blocs indépendants avancent en parallèle, une branche locale par bloc, intégrés sur une seule branche | Le modèle, la politique et les interfaces sont fixés ; les blocs ne partagent plus que ces signatures |
| 2026-12-22 | Une notice (`Record`) porte ses agents, lieux et événements en entier, au lieu de renvoyer à des tables d'entités | La politique s'applique alors à un seul objet. Les entités publiques se calculent depuis les notices publiées : rien d'autre ne peut les citer |
| 2026-12-22 | Les bornes de dates calculées portent la marque « dérivé », jamais mêlées à celles de la source | Un moissonneur doit pouvoir distinguer ce que le musée affirme |

## Ce qui dépend d'une personne

- Comptes de signature Apple et Microsoft, et au nom de qui distribuer.
- Une institution pilote par métier.
- Un panel d'au moins dix personnes non informaticiennes.
- Un audit de sécurité indépendant.
- La fusion vers `main`, les publications de versions et le changement de nom des dépôts.
