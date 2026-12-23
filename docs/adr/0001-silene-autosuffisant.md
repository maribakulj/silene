# ADR 0001 : Silene se suffit à lui-même

Statut : **accepté** par le mainteneur le 22 décembre 2026, révisé le même jour. La première rédaction laissait à Palomar des fonctions dont Silene a besoin. Le mainteneur l'a corrigée : ce sont deux produits, pour des publics différents.
Remplace l'[ADR-002](https://github.com/maribakulj/silene/blob/main/docs/adr-002-compiler-separation.md) de l'ancien Silene.

## Contexte

L'ADR-002 confiait à un compilateur documentaire externe la lecture riche de LIDO, le modèle canonique, la normalisation des dates, Linked Art et le CIDOC CRM. Or les personnes à qui Silene s'adresse installent un logiciel et n'en installeront pas un second. Une fonction laissée ailleurs est pour elles une fonction absente.

## Décision

**La V1 de Silene contient tout ce qu'il faut pour connecter, comprendre, contrôler et publier une collection.** Elle n'appelle, ne recommande et ne suppose aucun autre produit.

« Palomar le fait déjà » n'est jamais une raison d'écarter une fonction. Chaque exclusion du plan doit tenir par une raison propre à Silene, que l'on peut lire et contester. Réécrire dans Silene ce qui existe dans Palomar est normal dès lors que Silene en a besoin.

Entrent donc dans Silene, en plus de la lecture et de l'écriture des formats :

- l'alignement des termes de l'institution (types, matières, techniques) sur l'AAT, sans quoi Linked Art est peu exploitable ;
- le rapprochement des personnes, lieux et organisations avec IdRef, VIAF, ULAN, GND, Wikidata ou GeoNames, **proposé et jamais appliqué sans accord** ;
- la réunion des notices qui citent le même agent, quand elles donnent le même identifiant.

## Ce qui ne change pas

Silene n'affirme rien de plus que la source ou que l'opérateur. Une valeur calculée est marquée comme déduite, et une proposition reste une proposition tant que personne ne l'a acceptée. Cette règle protège les institutions qui publient. Elle ne partage pas le travail entre deux produits.

## Rapport avec Palomar

Palomar sert au développement, pas à l'usage. Ses tables de vocabulaire LIDO fournissent le point de départ de celles de Silene, qui évoluent ensuite seules. Ses sorties sont une référence de comparaison parmi d'autres, après les schémas officiels et la notice source.

Plusieurs de ces tables déclarent reprendre la terminologie LIDO, sous CC BY 4.0. Le fichier `NOTICE` de Silene portera ces attributions.

## Conséquences

Les deux projets peuvent diverger sur un même cas. C'est accepté : chacun répond de ses résultats devant ses propres utilisateurs. Le coût est du travail en plus dans Silene, compté dans les lots du plan.
