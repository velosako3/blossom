// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * Reads a tracker tab in the JSON ArtistGrid's tracker API and yetracker.cc serve:
 * `{eras: [{name, cover_art, description, tracks: [{name: {title, raw, credits}, notes, track_length,
 * available_length, quality, links: [{url}], leak_date}]}]}`, or the flat form `{tracks: [{era, …}]}`.
 * [edits] marks every song of the tab as a fan edit (a "Remixes" tab).
 */
object TrackerParser {
    fun parse(root: JsonElement, artist: String, source: String, edits: Boolean = false): List<TrackerEra> {
        val o = root as? JsonObject ?: return emptyList()
        val ye = isYe(artist)
        (o["eras"] as? JsonArray)?.takeIf { it.isNotEmpty() }?.let { eras ->
            return eras.mapNotNull { e ->
                val era = e as? JsonObject ?: return@mapNotNull null
                val name = era.str("name")?.trim().orEmpty().ifEmpty { "Unknown" }
                val art = era.str("cover_art")
                val songs = (era["tracks"] as? JsonArray).orEmpty().mapNotNull { song(it, artist, name, art, source, edits, ye) }
                TrackerEra(name, art, era.str("description"), songs)
            }
        }
        val flat = (o["tracks"] as? JsonArray).orEmpty()
        return flat.mapNotNull { t -> (t as? JsonObject)?.let { it.str("era")?.trim().orEmpty().ifEmpty { "Unknown" } to it } }
            .groupBy({ it.first }, { it.second })
            .map { (era, tracks) -> TrackerEra(era, null, null, tracks.mapNotNull { song(it, artist, era, null, source, edits, ye) }) }
    }

    private fun song(e: JsonElement, artist: String, era: String, art: String?, source: String, edits: Boolean, ye: Boolean): TrackerSong? {
        val t = e as? JsonObject ?: return null
        val name = t["name"]
        val raw = when (name) {
            is JsonObject -> name.str("raw")
            is JsonPrimitive -> name.contentOrNull
            else -> null
        }.orEmpty()
        val credits = (name as? JsonObject)?.get("credits")?.let { c -> (c as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull } }
            ?.joinToString(" ")?.takeIf { it.isNotBlank() }
        var title = cleanTitle((name as? JsonObject)?.str("title") ?: raw.lineSequence().firstOrNull().orEmpty())
        if (title.isEmpty() || title.startsWith("[")) return null // "[Unknown Reused Songs]"-style group rows
        val notes = t.str("notes")
        val edit = edits || EDIT.containsMatchIn(raw) || notes?.let { EDIT.containsMatchIn(it) } == true
        if (edit && !Regex("""(?i)\b(?:yedit|fan\s*edit)\b""").containsMatchIn(title)) title += if (ye) " [Yedit]" else " [Fan Edit]"
        val links = (t["links"] as? JsonArray).orEmpty().mapNotNull { l ->
            when (l) {
                is JsonObject -> l.str("url")
                is JsonPrimitive -> l.contentOrNull
                else -> null
            }
        } + listOfNotNull(t.str("url")).filter { it.startsWith("http") }
        return TrackerSong(
            title = title,
            artist = artist,
            era = era,
            eraArtworkUrl = art,
            credits = credits,
            notes = notes,
            durationMs = parseLength(t.str("track_length")),
            kind = t.str("available_length")?.trim().orEmpty(),
            quality = t.str("quality")?.trim(),
            links = links.distinct(),
            leakDate = t.str("leak_date"),
            edit = edit,
            source = source,
        )
    }

    /** "3:45" or "1:02:03" → ms; anything else → 0. */
    fun parseLength(s: String?): Long {
        val parts = s?.trim()?.split(':')?.takeIf { it.size in 2..3 } ?: return 0
        val n = parts.map { it.trim().toLongOrNull() ?: return 0 }
        return (if (n.size == 3) n[0] * 3600 + n[1] * 60 + n[2] else n[0] * 60 + n[1]) * 1000
    }

    /** Drops the trackers' marker emoji (✨ ⭐ 🤖 🏆 …) and stray spacing; version tags like `[V2]` stay. */
    fun cleanTitle(s: String): String =
        s.lineSequence().firstOrNull().orEmpty().replace(MARKERS, "").replace(Regex("""\s+"""), " ").trim()

    internal fun isYe(artist: String) = Regex("""(?i)^(kanye|ye\b)""").containsMatchIn(artist.trim())

    private val MARKERS = Regex("""[\p{So}\p{Sk}\p{Cs}\u200d\ufe0f]""")
    private val EDIT = Regex("""(?i)\byedit|\bfan[\s-]?(?:made|edit|mix|bounce)|\bfanmade\b""")

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }
}
