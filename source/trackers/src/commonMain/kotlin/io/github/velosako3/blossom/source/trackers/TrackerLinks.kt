// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.github.velosako3.blossom.core.model.SourceKind
import io.github.velosako3.blossom.core.model.TrackId
import io.github.velosako3.blossom.source.untitled.UntitledLink
import io.github.velosako3.blossom.source.untitled.UntitledLinks

/**
 * The [TrackId] a tracker link plays as. untitled.stream and YouTube links play through their own sources; links to
 * the file hosts trackers use (pillows.su, imgur.gg, pixeldrain, froste, archive.org, plain audio files) become
 * `tk:<link>`, resolved by [TrackerHosts]. Anything else (a tweet, an article, an image) is not playable.
 */
fun trackIdForLink(raw: String): TrackId? {
    val url = normalizeLink(raw) ?: return null
    val host = hostOf(url)
    (UntitledLinks.parse(url) as? UntitledLink.Track)?.let { t ->
        return TrackId.of(SourceKind.UNTITLED, t.project?.let { p -> "$p/${t.slug}" } ?: t.slug)
    }
    youTubeId(url, host)?.let { return TrackId.of(SourceKind.YOUTUBE, it) }
    return if (TrackerHosts.canStream(url, host)) TrackId.of(SourceKind.TRACKER, url) else null
}

/** Trims, adds a scheme, and follows renames (pillowcase.su is now pillows.su). */
internal fun normalizeLink(raw: String): String? {
    var url = raw.trim().takeIf { it.isNotEmpty() } ?: return null
    if (!url.startsWith("http://") && !url.startsWith("https://")) return null
    url = url.replace("://pillowcase.su/", "://pillows.su/").replace("://www.pillowcase.su/", "://pillows.su/")
    return url
}

internal fun hostOf(url: String): String =
    url.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').lowercase().removePrefix("www.")

private val YT_WATCH = Regex("""[?&]v=([A-Za-z0-9_-]{11})""")
private val YT_SHORT = Regex("""^https?://(?:www\.)?youtu\.be/([A-Za-z0-9_-]{11})""")

private fun youTubeId(url: String, host: String): String? = when {
    host == "youtu.be" -> YT_SHORT.find(url)?.groupValues?.get(1)
    host == "youtube.com" || host == "m.youtube.com" || host == "music.youtube.com" -> YT_WATCH.find(url)?.groupValues?.get(1)
    else -> null
}
