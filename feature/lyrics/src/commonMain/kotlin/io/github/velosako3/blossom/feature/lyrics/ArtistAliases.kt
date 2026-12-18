// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics

/**
 * Artists whose unreleased songs circulate as uploads (untitled.stream, SoundCloud, YouTube) under fans' names.
 * [names] are safe to spot anywhere in a title ("carti", "lil uzi vert"); [nicknames] could be someone else on their
 * own (Travis the band, Uzi the Turkish rapper), so they count only in an uploader name with a leak-ish word after
 * them ("travis leaks", "uzi vault"). Ye is handled by [lyricsArtist].
 */
private class KnownArtist(val name: String, val names: List<String>, val nicknames: List<String> = emptyList())

private val KNOWN = listOf(
    KnownArtist("Playboi Carti", listOf("playboi carti", "carti")),
    KnownArtist("Lil Uzi Vert", listOf("lil uzi vert", "lil uzi", "uzi vert"), listOf("uzi")),
    KnownArtist("Chief Keef", listOf("chief keef", "keef"), listOf("sosa")),
    KnownArtist("Kendrick Lamar", listOf("kendrick lamar", "kendrick"), listOf("kdot", "k dot", "k.dot")),
    KnownArtist("Juice WRLD", listOf("juice wrld", "juicewrld"), listOf("juice", "999")),
    KnownArtist("Travis Scott", listOf("travis scott"), listOf("travis", "la flame")),
    KnownArtist("Ken Carson", listOf("ken carson")),
    KnownArtist("Destroy Lonely", listOf("destroy lonely")),
    KnownArtist("Frank Ocean", listOf("frank ocean"), listOf("frank")),
    KnownArtist("Tyler, The Creator", listOf("tyler, the creator", "tyler the creator"), listOf("tyler")),
    KnownArtist("Drake", listOf("drake"), listOf("drizzy")),
    KnownArtist("Future", emptyList(), listOf("future", "pluto")),
    KnownArtist("Young Thug", listOf("young thug", "thugger"), listOf("thug", "slime")),
    KnownArtist("XXXTENTACION", listOf("xxxtentacion")),
    KnownArtist("Lil Peep", listOf("lil peep"), listOf("peep")),
    KnownArtist("Yeat", listOf("yeat")),
    KnownArtist("Don Toliver", listOf("don toliver")),
    KnownArtist("Trippie Redd", listOf("trippie redd", "trippie")),
    KnownArtist("Pop Smoke", listOf("pop smoke")),
    KnownArtist("The Weeknd", listOf("the weeknd", "weeknd")),
    KnownArtist("Lil Wayne", listOf("lil wayne"), listOf("wayne", "weezy")),
    KnownArtist("Kid Cudi", listOf("kid cudi", "cudi")),
    KnownArtist("Gunna", listOf("gunna")),
    KnownArtist("NAV", emptyList(), listOf("nav")),
    KnownArtist("Rihanna", listOf("rihanna")),
)

private const val LEAKY = """break|leaks?|archive|vault|hub|news|updates?|daily|world|central|music|unreleased|snippets?|tv|files|fan|fans|stash|tracker|cdq"""

private fun loose(alias: String) = alias.split(Regex("""[\s.,]+""")).joinToString("""[\s._,.-]*""") { Regex.escape(it) }

private val UPLOADERS: List<Pair<Regex, String>> = KNOWN.flatMap { a ->
    a.names.map { Regex("""(?i)^${loose(it)}(?:[\s._-]*(?:$LEAKY))*$""") to a.name } +
        a.nicknames.map { Regex("""(?i)^${loose(it)}(?:[\s._-]*(?:$LEAKY))+$""") to a.name }
}

private val NAMED: List<Pair<Regex, String>> =
    listOf(Regex("""(?i)\bkanye\b""") to "Ye") + KNOWN.flatMap { a -> a.names.map { Regex("""(?i)\b${loose(it)}\b""") to a.name } }

/** The artist an uploader name stands for ("cartileaks", "Uzi Vault"), or null. */
fun uploaderArtist(uploader: String): String? = uploader.trim().let { u -> UPLOADERS.firstOrNull { it.first.matches(u) }?.second }

/** The first known artist [text] names outright ("XO Tour Llif3 (Lil Uzi Vert unreleased)"), or null. */
fun artistNamedIn(text: String): String? =
    NAMED.mapNotNull { (re, name) -> re.find(text)?.let { it.range.first to name } }.minByOrNull { it.first }?.second

/**
 * Other names a song goes by: the title without its brackets, what's in them ("Nitrous (Feel The Love)"), and each
 * side of a slash ("Can't Tell Me Nothing / Hold On"). Trackers list songs this way; the sites file one of them.
 */
fun alternateTitles(title: String): List<String> {
    val slash = title.split(" / ").map { it.trim() }.filter { it.isNotEmpty() }
    if (slash.size > 1) return slash
    val groups = BRACKETS.findAll(title).map { it.groupValues[1].trim() }.filter { it.length >= 2 && !it.all { c -> c.isDigit() || c == '?' } }.toList()
    if (groups.isEmpty()) return emptyList()
    val base = title.replace(BRACKETS, " ").replace(Regex("""\s+"""), " ").trim()
    return (listOf(base) + groups).filter { it.isNotEmpty() && it != title }.distinct()
}

private val BRACKETS = Regex("""\s*[(\[{]([^)\]}]+)[)\]}]""")
