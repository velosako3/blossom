// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.feature.lyrics

/**
 * blossom shows lyrics uncensored. Sources mask swears with asterisks ("f**k", "n***a"); a masked word whose
 * letters fit a known word becomes that word, keeping its case. A word that is only asterisks says nothing about
 * which word it was, so it stays as it is.
 */
fun Lyrics.uncensored(): Lyrics = when (this) {
    is Lyrics.Plain -> copy(text = uncensor(text))
    is Lyrics.LineSynced -> copy(lines = lines.map(::uncensorLine))
    is Lyrics.WordSynced -> copy(lines = lines.map(::uncensorLine))
}

private fun uncensorLine(line: io.github.velosako3.blossom.feature.lyrics.providers.LyricLine): io.github.velosako3.blossom.feature.lyrics.providers.LyricLine {
    if ('*' !in line.text && line.background == null) return line
    return line.copy(
        text = uncensor(line.text),
        words = line.words.map { w ->
            val t = uncensor(w.text)
            // Masks keep the word's length, so syllable ranges still fit; if not, drop them rather than misplace them.
            if (t == w.text) w else w.copy(text = t, syllables = if (t.length == w.text.length) w.syllables else emptyList())
        },
        background = line.background?.let(::uncensorLine),
    )
}

private val MASKED = Regex("""[\p{L}*]*\*[\p{L}*]*""")

// Most common first: a mask two words fit ("s**t") takes the likelier one.
private val WORDS = """
    fuck fucking fuckin fucked fucker fuckers fucks motherfucker motherfuckers motherfuckin motherfucking
    shit shits shitty bullshit nigga niggas nigger niggers bitch bitches bitchin ass asses asshole assholes
    damn goddamn dick dicks pussy pussies hoe hoes cunt cunts cock cocks whore whores slut sluts
    fag fags faggot faggots bastard bastards piss pissed tits titties hell dyke dykes retard retarded
""".trim().split(Regex("""\s+"""))

fun uncensor(text: String): String {
    if ('*' !in text) return text
    return MASKED.replace(text) { m ->
        val masked = m.value
        if (masked.none { it.isLetter() }) return@replace masked
        val lower = masked.lowercase()
        val word = WORDS.firstOrNull { w -> w.length == lower.length && w.indices.all { lower[it] == '*' || lower[it] == w[it] } }
            ?: return@replace masked
        when {
            masked.filter { it.isLetter() }.let { it.length > 1 && it.all(Char::isUpperCase) } -> word.uppercase()
            masked.first().isUpperCase() -> word.replaceFirstChar { it.uppercase() }
            else -> word
        }
    }
}
