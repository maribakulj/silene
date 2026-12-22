# ADR 0001 : la conversion documentaire vit dans Silene-R

Statut : **accepté** par le mainteneur le 22 décembre 2026 (décision DR-1 du [plan](../plan.md)).
Remplace, pour Silene-R, l'[ADR-002 de Silene](https://github.com/maribakulj/silene/blob/main/docs/adr-002-compiler-separation.md). Celui-ci reste en vigueur pour le Silene Python, dont les importeurs LIDO, EAD et MARC demeurent gelés.

## Contexte

L'ADR-002 confie à un compilateur documentaire externe la lecture riche de LIDO, le modèle canonique, la normalisation des dates et les projections Linked Art et CIDOC CRM. Il voulait éviter deux sources de vérité, l'inflation de l'application et l'obligation d'installer une JVM.

Ses conditions de réexamen ne sont pas réunies : Palomar, que nous tenons pour ce compilateur, est actif. Le changement vient d'ailleurs. Silene-R doit servir des musées, donc lire et publier LIDO, Linked Art et le CIDOC CRM sans composant supplémentaire, et tenir dans un seul binaire. Avec l'ADR-002, un musée installerait Java 21 pour obtenir la fonction principale du produit.

## Décision

Silene-R lit et écrit lui-même LIDO, et produit lui-même Linked Art et le CIDOC CRM 7.1.3. Il porte le modèle d'entités et la normalisation des dates.

**La limite est ce que la source affirme.** Silene-R transcrit des énoncés, il n'en produit pas. Une valeur déduite n'est admise que si une règle fermée la calcule à partir d'une seule valeur de la source, et elle est alors marquée comme déduite. Le cas prévu est celui des bornes d'une date.

| Dans Silene-R | Reste à Palomar |
|---|---|
| lecture de LIDO 1.0 et 1.1, MARC, EAD, Dublin Core, CSV | rapprochement d'autorités, fusion d'agents entre institutions |
| modèle d'entités, énoncés avec langue, origine et certitude | regroupement en œuvres et expressions |
| bornes de dates par grammaire fermée | inférence, liens déduits entre événements |
| écriture LIDO, Linked Art, CIDOC CRM, Dublin Core, schema.org | propositions soumises à un curateur |
| compte rendu des valeurs non reprises | conversions entre formats hors de la publication |

Silene-R n'appelle jamais Palomar, ni à l'exécution, ni à la compilation, ni en CI.

## Comment éviter deux sources de vérité

C'est le risque que l'ADR-002 nommait en premier, et cette décision l'accepte en l'encadrant.

1. **Les tables de vocabulaire ont une seule origine**, `resources/palomar/vocab/lido/` dans Palomar. Silene-R en garde une copie générée, avec le commit d'origine et une empreinte vérifiée en CI. Une correction se fait dans Palomar, puis la copie est régénérée. Elle n'est jamais modifiée à la main.
2. **Les règles de modélisation sont réécrites, et comparées.** Les sorties de Palomar sur un corpus figé sont versionnées dans Silene-R. Chaque différence est corrigée ou inscrite, avec sa raison, dans un fichier relu.
3. **Palomar n'est pas la vérité.** Quand les deux divergent, les schémas officiels, les domaines et codomaines du CRM et la notice source tranchent. Si Palomar a tort, on le lui signale.

Les tables ne sont pas toutes l'œuvre de Palomar : plusieurs déclarent reprendre la terminologie LIDO, sous CC BY 4.0. La copie conserve le champ `:source` de chaque table, et le fichier `NOTICE` de Silene-R porte ces attributions.

## Conséquences

Un musée installe un binaire et obtient LIDO, Linked Art et le CRM. La politique de publication s'applique entre la lecture et l'écriture, dans le même processus et sous le contrôle des types.

En contrepartie, les lots R2 et R3 sont à écrire en entier et comptent parmi les plus lourds du plan. Silene-R devra suivre lui-même les évolutions de LIDO et de Linked Art. Toute demande de rapprochement ou d'enrichissement sera refusée ici et renvoyée à Palomar : sans cette discipline, l'inflation que craignait l'ADR-002 se produira.

## Réexaminer si

- les écarts inscrits avec Palomar augmentent d'un lot à l'autre au lieu de se résorber ;
- une fonction demandée par un pilote exige de franchir la limite de ce que la source affirme.
