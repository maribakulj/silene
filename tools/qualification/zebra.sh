#!/usr/bin/env bash
# zebra.sh: SRU, by the Zebra of the distribution (idzebra-2.0-utils and
# libidzebra-2.0-modules), on MARC 21 records. The hidden record is in another
# database of the same server.
source "$(dirname "$0")/common.sh"
PORT="${SILENE_Q_PORT:-9281}"
URL="http://127.0.0.1:$PORT/books"
mkdir -p "$WORK/public" "$WORK/staff" "$WORK/register"
cat >"$WORK/zebra.cfg" <<CFG
profilePath: $WORK:/usr/share/idzebra-2.0/tab
modulePath: $(dirname "$(dpkg -L libidzebra-2.0-mod-dom | grep 'mod-dom\.so$')")
attset: bib1.att
encoding: UTF-8
recordType.xml: dom.dom.xml
recordId: file
storeKeys: 1
storeData: 1
register: $WORK/register:1G
CFG
cat >"$WORK/dom.xml" <<'XML'
<dom xmlns="http://indexdata.com/zebra-2.0">
  <extract name="index"><xslt stylesheet="index.xsl"/></extract>
  <retrieve name="marcxml"/>
</dom>
XML
cat >"$WORK/index.xsl" <<'XML'
<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"
    xmlns:z="http://indexdata.com/zebra-2.0" xmlns:m="http://www.loc.gov/MARC21/slim">
  <xsl:template match="/m:record">
    <z:record z:id="{m:controlfield[@tag='001']}">
      <z:index name="Title:w"><xsl:value-of select="m:datafield[@tag='245']/m:subfield[@code='a']"/></z:index>
    </z:record>
  </xsl:template>
</xsl:stylesheet>
XML
cat >"$WORK/cql.txt" <<'TXT'
set.cql = info:srw/cql-context-set/1/cql-v1.1
set.dc = info:srw/cql-context-set/1/dc-v1.1
index.cql.serverChoice = 1=4
index.cql.allRecords = 1=_ALLRECORDS 2=103
index.dc.title = 1=4
relation.eq = 2=3
relation.scr = 2=3
position.any = 3=3 6=1
structure.* = 4=1
truncation.none = 5=100
TXT
cat >"$WORK/yazgfs.xml" <<XML
<yazgfs>
  <listen id="web">tcp:127.0.0.1:$PORT</listen>
  <server id="sru" listenref="web">
    <directory>$WORK</directory>
    <config>zebra.cfg</config>
    <cql2rpn>cql.txt</cql2rpn>
    <explain xmlns="http://explain.z3950.org/dtd/2.0/">
      <serverInfo protocol="SRU" version="1.1">
        <host>127.0.0.1</host><port>$PORT</port><database>books</database>
      </serverInfo>
      <databaseInfo><title>Silene Q</title></databaseInfo>
      <schemaInfo>
        <schema name="marcxml" identifier="info:srw/schema/1/marcxml-v1.1"><title>MARCXML</title></schema>
      </schemaInfo>
    </explain>
  </server>
</yazgfs>
XML
book() { # NUMBER TITLE
    cat <<XML
<record xmlns="http://www.loc.gov/MARC21/slim"><leader>00000nam a2200000 a 4500</leader>
<controlfield tag="001">q$1</controlfield>
<datafield tag="024" ind1="8" ind2=" "><subfield code="a">Q.$1</subfield></datafield>
<datafield tag="100" ind1="1" ind2=" "><subfield code="a">Martin$1, Anne</subfield></datafield>
<datafield tag="245" ind1="1" ind2="0"><subfield code="a">$2</subfield></datafield>
<datafield tag="260" ind1=" " ind2=" "><subfield code="c">190$1</subfield></datafield>
<datafield tag="540" ind1=" " ind2=" "><subfield code="a">Droits Q.$1</subfield></datafield></record>
XML
}
index() { # DATABASE FOLDER
    (cd "$WORK" && zebraidx -c zebra.cfg -t dom.dom.xml -d "$1" update "$2") >>"$WORK/index.log" 2>&1
}
book 1 "$ONE" >"$WORK/public/1.xml"; book 2 "$TWO" >"$WORK/public/2.xml"; book 3 "$THREE" >"$WORK/public/3.xml"
book 4 "$CANARY" >"$WORK/staff/4.xml"
(cd "$WORK" && zebraidx -c zebra.cfg init) >"$WORK/index.log" 2>&1
index books public
index staff staff
keep zebra zebrasrv -f "$WORK/yazgfs.xml"
wait_for "$URL"
later WORK CHANGED book index <<'SH'
book 1 "$CHANGED" >"$WORK/public/1.xml"
mv "$WORK/public/2.xml" "$WORK/staff/2.xml"
rm "$WORK/public/3.xml"
index books public
index staff staff
SH
tell "SILENE_Q_URL=$URL"
