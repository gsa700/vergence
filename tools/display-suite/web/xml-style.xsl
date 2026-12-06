<?xml version="1.0"?>
<!-- Turns web/xml-feed.xml into a green page titled with its item count. -->
<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns="http://www.w3.org/1999/xhtml">
<xsl:template match="/feed">
<html><head><title>xslt items <xsl:value-of select="count(item)"/></title></head>
<body style="margin:0;background:rgb(32,160,96);color:white;font:32px sans-serif">
<xsl:for-each select="item"><p><xsl:value-of select="."/></p></xsl:for-each>
</body></html>
</xsl:template>
</xsl:stylesheet>
