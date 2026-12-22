# Logiciels certifiés

**Certifié** veut dire : installé par un programme sur les machines de GitHub, dans la version nommée ici, rempli, puis lu par Silene depuis la seule adresse qu'une personne taperait. Rien n'est dit des autres versions.

Passages de référence, le 22 décembre 2026 : [51050655308](https://github.com/maribakulj/silene-r/actions/runs/51050655308), sur le commit `24c34be` ; pour DSpace, [51059083470](https://github.com/maribakulj/silene-r/actions/runs/51059083470), sur `7814326`.

| Logiciel | Versions | Ce que Silene lit | Ce qui était caché, et l'est resté |
|---|---|---|---|
| Koha | 25.11.11 | OAI-PMH, MARC | une notice supprimée de l'affichage public |
| PMB | 8.1.1.8 | OAI-PMH, format propre à PMB | une notice dont le statut n'est pas public ; la source OAI de PMB ne la donne pas |
| AtoM | 2.10.2 | OAI-PMH, Dublin Core | un brouillon, une description interdite aux visiteurs |
| ArchivesSpace | 4.1.1 | OAI-PMH, EAD | un instrument de recherche, une partie et une note non publiés |
| CollectiveAccess | 2.0.9, 2.0.12 | son interface, avec un compte | une fiche privée, une fiche privée liée à une fiche publique |
| DSpace | 8.2, 9.2 | son interface publique | un document retiré |
| Omeka S | 4.1.1, 4.2.1 | son interface publique | un contenu, une collection et une valeur privés |
| Omeka Classic | 3.2 | son interface publique, activée | un contenu non public |
| Piwigo | 16.2.0 | son interface publique | une photo d'un album privé |
| ResourceSpace | 10.6 | son interface, avec un compte et une clé | une ressource confidentielle, une autre en attente de relecture |
| Elasticsearch | 7.17.29, 8.15.3 | l'index, copié ou interrogé à chaque visite | les lignes que la colonne de visibilité cache |
| OpenSearch | 1.3.20, 2.19.8 | idem | idem |
| Solr | 9.11.0, 10.1.0 | idem | idem |

## Ce que l'essai prouve

1. Depuis l'adresse, Silene nomme le logiciel et trouve son interface, ou dit quel compte il faut.
2. Il lit les trois fiches publiques et les publie, ni plus ni moins.
3. La fiche cachée ne laisse aucune trace dans les fichiers de Silene : son titre y est cherché octet par octet.
4. Une seconde lecture retrouve les trois mêmes fiches.

Pour les moteurs de recherche, s'y ajoute l'interrogation directe de 240 fiches construites : totaux, filtres, tris, pages et adresse de chaque fiche, comparés à un calcul fait à part ([ADR 0002](adr/0002-recherche-directe.md)).

## Ce qu'il ne prouve pas

- Trois fiches simples ne sont pas un catalogue : ni le volume, ni la richesse des champs, ni les réglages propres à une institution ne sont essayés ainsi. L'essai compare le nombre de fiches et cherche leurs titres, pas chaque champ.
- Une fiche modifiée, supprimée ou cachée après la première lecture n'est essayée que sur des serveurs construits, pas sur ces logiciels.
- Les images ne sont pas essayées ici.
- Pour ResourceSpace, PMB et les moteurs de recherche, le logiciel ne dit pas à Silene que ses fiches sont publiques : la personne le confirme, et l'essai le fait à sa place.

## Pas encore certifiés

- **CollectionSpace, museum-digital, Phraseanet** : aucun essai sur un logiciel installé. Leur lecture est vérifiée sur des réponses enregistrées ou construites.

## Tenir cette liste

Les essais sont dans `.github/workflows/qualification.yml` et `tools/qualification/`. Ils repassent chaque lundi et à chaque changement de la lecture des sources. L'assistant montre les versions de `CERTIFIED`, dans `crates/silene-sources/src/software.rs`. Un test vérifie que chacune figure dans ce tableau et parmi les essais. Une version n'y entre qu'après un passage vert.

Les archives des fournisseurs sont gardées d'un passage à l'autre : un site en panne ne cache pas un résultat. Chacune doit avoir l'empreinte inscrite dans `tools/qualification/archives.sha256`, gardée ou téléchargée. Koha, AtoM, DSpace et ResourceSpace viennent de leurs dépôts, qui doivent répondre.
