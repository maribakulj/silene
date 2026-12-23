# Your software, step by step

*[En français](../../guide/logiciels.md)*

What Silene's assistant will tell you to do, software by software. The steps use the words of its own screens, checked in its documentation; an updated software may have changed them. Yours is not here? An export as an Excel or CSV sheet nearly always works.

**"The folder Silene watches"**: when asked where your catalogue is, choose **A folder on this computer** rather than **A file**. Silene then takes by itself whatever you drop there. When Silene is on a server, the choice is called **A folder on the server**: Silene only offers the folders that the person who looks after the server has let it read, and writes the message to send them if there is none yet.

## Libraries

### Koha

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. Open More > Administration > System preferences, "Web services" tab.
2. Set the "OAI-PMH" preference to "Enable".
3. Leave "OAI-PMH:ConfFile" empty: Koha then offers the marcxml format itself, which Silene reads.
4. Save, then give Silene the public catalogue's address again.

[Official documentation](https://koha-community.org/manual/25.11/en/html/webservicespreferences.html)

To export a file:

1. Open More > Cataloging > Export > Export catalog data, "Export bibliographic records" tab.
2. Clear the selected libraries if you also want the records without items.
3. Choose the MARCXML file format, click "Export bibliographic records", and put the file in the folder Silene watches.

[Official documentation](https://koha-community.org/manual/25.11/en/html/cataloging.html)

### PMB

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. Open Administration > Connectors > "Sets for the outcoming connectors" and choose "Add a set", of the multi-criteria record search type.
2. In Cataloguing, run a multi-criteria search on the record status, with only the statuses visible in the OPAC.
3. On the result, choose "Copy to a set for the outcoming connectors", then your set.
4. Open Administration > Connectors > "Outcoming connectors" and, for the OAI connector, add a source that contains this set, without the items.
5. Give Silene the address of this source: PMB's, followed by ws/connector_out.php?source_id= and the source's number.

[Official documentation](https://forge.sigb.net/projects/pmb/files)

### Syracuse

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the public catalogue's OAI-PMH or SRU server to be opened, or for a regular MARC export without patron data.

### Decalog

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the public catalogue's OAI-PMH or SRU server to be opened, or for a regular MARC export without patron data.

### Orphée

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the public catalogue's OAI-PMH or SRU server to be opened, or for a regular MARC export without patron data.

### Primo / Alma

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. In Alma, open Configuration > General > External Systems > Integration Profiles, then "Add Integration Profile".
2. Choose the type "OAI Repository Definition", then "Active", and save. Only one profile of this type is possible: edit the one that exists.
3. Then set up an OAI publishing profile for only the records the public can see.
4. Give Silene the address shown in "Repository Base URL".

[Official documentation](https://knowledge.ag-software.clarivate.com/alma/en-us/Product_Documentation/Integrations_with_External_Systems/Setting_Up_OAI_Integration.html)

### Aspen Discovery

Silene reads it from an exported file, or through an access the vendor opens for you.

Aspen shows the catalogue of another software (Koha, Polaris, Sierra…). Give Silene the OAI-PMH address of that one.

### WinBIAP

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the public catalogue's OAI-PMH or SRU server to be opened, or for a regular MARC export without patron data.

## Archives

### AtoM

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. Logged in as an administrator, open Admin > Plugins.
2. Tick "arOaiPlugin", then "Save".
3. In Admin > Settings > OAI repository, leave "Require API key authentication" on "no".
4. If nothing changes, your IT service must restart the web server and clear AtoM's cache.

[Official documentation](https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/oai-pmh/)

To export a file:

1. Add the fonds to share to the clipboard, then open Clipboard > "Go to clipboard".
2. Choose "Export", the XML format and "Include descendants".
3. Do not tick "Include draft records".
4. When the file is ready, unzip it into the folder Silene watches.

[Official documentation](https://www.accesstomemory.org/en/docs/2.10/user-manual/import-export/export-xml/)

### ArchivesSpace

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. In the staff interface, System menu, open "Manage OAI-PMH Settings".
2. In your repository's OAI settings, check that "OAI Harvesting Disabled?" is not ticked.
3. Ask your IT service to open it on the public site: it answers on the server's port 8082, at /oai. Unpublished records are not in it.

[Official documentation](https://docs.archivesspace.org/architecture/oai-pmh/)

To export a file:

1. Open a resource, then Export > "Download EAD", without "Include unpublished".
2. Put each resource's file in the folder Silene watches.

[Official documentation](https://github.com/archivesspace/archivesspace/blob/v4.1.1/frontend/config/locales/en.yml)

### Ligeo

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the portal's OAI-PMH server to be opened, or for an EAD export of the published finding aids.

### Mnesys

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the portal's OAI-PMH server to be opened, or for an EAD export of the published finding aids.

### Arkothèque

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for the portal's OAI-PMH server to be opened, or for an EAD export of the published finding aids.

## Museums

### CollectionSpace

Silene reads it directly, at the address of your public catalogue.

Give the address of CollectionSpace's public gateway (…/gateway/name).

### museum-digital

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. There is nothing to switch on: give Silene your museum-digital portal's address followed by /oai. Only published objects are in it.

[Official documentation](https://blog.museum-digital.org/2025/11/24/making-interoperability-easy/)

### MuseumPlus

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for a LIDO export of the published records, dropped regularly into a folder Silene watches, or for OAI-PMH access in LIDO.

### TMS / eMuseum

Silene reads it from an exported file, or through an access the vendor opens for you.

In eMuseum, the administrator can enable the JSON output of the published objects. Otherwise, ask for a LIDO export from TMS.

### EMu (Axiell)

Silene reads it from an exported file, or through an access the vendor opens for you.

EMu opens an OAI-PMH server with its IMu web services: ask Axiell or your IT service to install it, then give Silene its address.

### Micromusée

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Webmuseo

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Flora musées

Silene reads it from an exported file, or through an access the vendor opens for you.

Flora can open an OAI-PMH server: ask the vendor to enable it. Meanwhile, make a full export to Joconde and give Silene the resulting folder, pictures included.

### S-Museum (SKINsoft)

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Actimuseo

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Supremia (AIDEL)

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Modus Museum (AVENVEO)

Silene reads it from an exported file, or through an access the vendor opens for you.

In your software, make a full export to Joconde, then give Silene the resulting folder, pictures included. To be kept up to date without doing anything, ask the vendor for OAI-PMH access, in LIDO if possible.

### Navigart

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for a LIDO export of the published records, dropped regularly into a folder Silene watches, or for OAI-PMH access in LIDO.

### GColl (Videomuseum)

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for a LIDO export of the published records, dropped regularly into a folder Silene watches, or for OAI-PMH access in LIDO.

### Armadillo muse

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask for a LIDO export of the published records, dropped regularly into a folder Silene watches, or for OAI-PMH access in LIDO.

## Photo libraries

### Piwigo

Silene reads it directly, at the address of your public catalogue.

Make the albums to show public: Silene reads what a visitor without an account sees.

### ResourceSpace

Silene reads it directly, with an account or a key you create for it.

So that Silene can read it:

1. In Admin > Users, create a user in a group that only sees the resources to share and cannot change anything.
2. Open this user's page and copy its "Private API key".
3. Give Silene the user's name and this key.

[Official documentation](https://www.resourcespace.com/knowledge-base/api/)

To export a file:

1. Show the resources to share, with a search or a collection.
2. In the Actions menu, choose "CSV Export - metadata".
3. Put the file in the folder Silene watches: it will ask you what each column means.

[Official documentation](https://www.resourcespace.com/knowledge-base/user/csv-export)

### Phraseanet

Silene reads it directly, with an account or a key you create for it.

In Phraseanet, create a user limited to the collections to share, then an API application in its name, and give Silene its token.

### Ajaris

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask the vendor for read access to the public records (OAI-PMH if possible). Meanwhile, an export to a folder Silene watches is enough.

### Keepeek

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask the vendor for read access to the public records (OAI-PMH if possible). Meanwhile, an export to a folder Silene watches is enough.

## All trades

### CollectiveAccess

Silene reads it directly, with an account or a key you create for it.

So that Silene can read it:

1. In Providence, open Manage > Access control > Access roles, then "New role".
2. Give this role only "Use GraphQL services" and the search of objects and collections, with no right to change anything.
3. In Manage > Access control > User logins, create a "New user" that only has this role.
4. Give Silene Providence's address, and this user's name and password.

[Official documentation](https://github.com/collectiveaccess/providence/blob/2.0.9/app/conf/user_actions.conf)

### Omeka S

Silene reads it directly, at the address of your public catalogue.

Have the site's /api address opened: some hosts block it.

### Omeka Classic

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. With a "Super" account, open Settings, at the top of the dashboard, then the "API" tab.
2. Tick "Enable API", then "Save Changes".

[Official documentation](https://omeka.org/classic/docs/Admin/Settings/API_Settings/)

### DSpace

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. Ask your IT service to check, in config/modules/oai.cfg, the line "oai.enabled = true".
2. After a change, Tomcat must be restarted.
3. Give Silene the address of DSpace's server, followed by /oai/request.

[Official documentation](https://github.com/DSpace/DSpace/blob/dspace-9.1/dspace/config/modules/oai.cfg)

To export a file:

1. Logged in as an administrator, open Export > Metadata and choose the community or collection to share.
2. In "Processes", download the CSV file it made and put it in the folder Silene watches.

[Official documentation](https://github.com/DSpace/dspace-angular/blob/dspace-9.1/src/assets/i18n/en.json5)

### Axiell Collections / Adlib

Silene reads it from an exported file, or through an access the vendor opens for you.

Ask Axiell for the address of your catalogue's OAI-PMH server (oai.ashx) or public API (wwwopac.ashx).

To export a file:

1. In Axiell Collections, tick the records you may publish in the Result set View.
2. In this view's toolbar, choose "Export", leave "Marked", and take "Csv" in the "Format" list.
3. Add only the fields the public may see with "Add", then "OK".
4. Put the file in the folder Silene watches: it will ask you what each column means.

[Official documentation](https://help.collections.axiell.com/en/Topics/Export.htm)

### CONTENTdm

Silene reads it directly, at the address of your public catalogue.

So that Silene can read it:

1. In CONTENTdm Administration, open the "Server" tab, then "Harvesting".
2. On the "OAI" line, choose "edit", then "Yes" in the list, and save.
3. Leave "Collections" empty: all published, unrestricted collections are then offered.
4. Give Silene the site's address followed by /oai/oai.php.

[Official documentation](https://help.oclc.org/Metadata_Services/CONTENTdm/CONTENTdm_Administration/Server_Administration/020Harvesting)

### Elasticsearch

Silene reads it directly, at the address of your public catalogue.

Give Silene an address it can reach and, if the engine is protected, a key limited to reading the catalogue's index.

### OpenSearch

Silene reads it directly, at the address of your public catalogue.

Give Silene an address it can reach and, if the engine is protected, a key limited to reading the catalogue's index.

### Solr

Silene reads it directly, at the address of your public catalogue.

Give Silene an address it can reach and, if the engine is protected, a key limited to reading the catalogue's index.
