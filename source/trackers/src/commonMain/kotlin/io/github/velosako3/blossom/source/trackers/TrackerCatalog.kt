// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.source.trackers

import io.ktor.client.HttpClient
import io.ktor.client.request.get
import io.ktor.client.request.header
import io.ktor.client.statement.bodyAsText
import io.ktor.http.HttpHeaders
import io.ktor.http.encodeURLParameter
import io.ktor.http.encodeURLPathPart
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import okio.FileSystem
import okio.Path
import kotlin.time.Clock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours

/** An artist with one or more trackers ([trackers]: ArtistGrid tracker IDs, a Google Sheet ID or a site name). */
@Serializable
data class TrackerArtist(val name: String, val trackers: List<String>)

/**
 * Every unreleased song of an artist, from every source blossom knows:
 * - ArtistGrid's tracker API (`trackerapi.artistgrid.cx/sh/<id>/`): the artist's main tracker and its alternates,
 *   plus a "Remixes" tab where a tracker has one (those songs are fan edits);
 * - yetracker.cc (`/api/tab/main`) for Ye;
 * - archive.org: audio uploads credited to the artist that are collections of leaks or unreleased songs.
 * The same song from several trackers is kept once (same link, or same name in the same era), with all its links.
 *
 * Catalogues are kept in [cacheDir] for [maxAge]; a stale one is still returned when the network is down.
 */
class TrackerCatalog(
    private val http: HttpClient,
    private val cacheDir: Path?,
    private val fs: FileSystem? = if (cacheDir != null) FileSystem.SYSTEM else null,
    private val clock: Clock = Clock.System,
    private val maxAge: Duration = 12.hours,
) {
    private val json = Json { ignoreUnknownKeys = true }
    private val memory = mutableMapOf<String, ArtistCatalog>()
    private val lock = Mutex()
    private var artistList: Pair<Long, List<TrackerArtist>>? = null

    /** All artists on ArtistGrid, alternates grouped under one name; [CURATED] first. Falls back to [CURATED] offline. */
    suspend fun artists(): List<TrackerArtist> {
        artistList?.let { (at, list) -> if (clock.now().toEpochMilliseconds() - at < 1.days.inWholeMilliseconds) return list }
        val cached = readCache<List<TrackerArtist>>("artists.json")
        val list = try {
            val csv = http.get(ARTISTS_CSV) { header(HttpHeaders.UserAgent, TrackerHosts.USER_AGENT) }.bodyAsText()
            groupArtists(parseArtistsCsv(csv)).takeIf { it.isNotEmpty() }?.also { writeCache("artists.json", it) }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { null } ?: cached ?: CURATED
        val merged = (CURATED.map { c -> list.firstOrNull { it.name.equals(c.name, ignoreCase = true) }?.let { it.copy(trackers = (c.trackers + it.trackers).distinct()) } ?: c } +
            list.filter { a -> CURATED.none { it.name.equals(a.name, ignoreCase = true) } })
        artistList = clock.now().toEpochMilliseconds() to merged
        return merged
    }

    /** [artist]'s catalogue; [refresh] skips the cache. */
    suspend fun catalog(artist: TrackerArtist, refresh: Boolean = false): ArtistCatalog = lock.withLock {
        val key = cacheKey(artist.name)
        val now = clock.now().toEpochMilliseconds()
        val known = memory[key] ?: readCache<ArtistCatalog>("$key.json")
        if (!refresh && known != null && now - known.fetchedAtMs < maxAge.inWholeMilliseconds) return known.also { memory[key] = it }
        val fresh = try { fetch(artist, now) } catch (e: CancellationException) { throw e } catch (e: Exception) { if (known != null) return known; throw e }
        if (fresh.eras.isEmpty() && known != null) return known
        memory[key] = fresh
        writeCache("$key.json", fresh)
        fresh
    }

    private suspend fun fetch(artist: TrackerArtist, now: Long): ArtistCatalog = coroutineScope {
        val name = artist.name
        val trackers = artist.trackers.map { id -> async { runCatching { tracker(id, name) }.onFailure { if (it is CancellationException) throw it }.getOrDefault(emptyList()) } }
        val yeSite = if (TrackerParser.isYe(name)) async { runCatching { yetracker(name) }.getOrDefault(emptyList()) } else null
        val archive = async { runCatching { archive(name) }.onFailure { if (it is CancellationException) throw it }.getOrDefault(emptyList()) }
        val all = trackers.awaitAll() + listOfNotNull(yeSite?.await()) + listOf(archive.await())
        if (all.all { it.isEmpty() }) throw IllegalStateException("no tracker answered for $name")
        ArtistCatalog(name, merge(all), now)
    }

    private suspend fun tracker(id: String, artist: String): List<TrackerEra> {
        val base = "https://trackerapi.artistgrid.cx/sh/${id.encodeURLPathPart()}/"
        val main = getJson(base) ?: return emptyList()
        val eras = TrackerParser.parse(main, artist, "ArtistGrid")
        // A "Remixes" tab: fan edits and remixes, kept as their own group.
        val tabs = (main as? JsonObject)?.get("tabs") as? JsonArray
        val remixSlug = tabs.orEmpty().mapNotNull { it as? JsonObject }
            .firstOrNull { (it["name"] as? JsonPrimitive)?.contentOrNull?.contains("remix", ignoreCase = true) == true }
            ?.let { (it["slug"] as? JsonPrimitive)?.contentOrNull }
        val remixes = remixSlug?.let { slug -> getJson("$base?tab=${slug.encodeURLParameter()}") }
            ?.let { TrackerParser.parse(it, artist, "ArtistGrid", edits = true) }.orEmpty()
            .map { it.copy(name = "${it.name} · ${if (TrackerParser.isYe(artist)) "Yedits" else "Fan edits"}") }
        return eras + remixes
    }

    private suspend fun yetracker(artist: String): List<TrackerEra> =
        getJson("https://yetracker.cc/api/tab/main")?.let { TrackerParser.parse(it, artist, "yetracker.cc") }.orEmpty()

    /** archive.org items credited to [artist] that collect unreleased songs; each item becomes an era. */
    private suspend fun archive(artist: String): List<TrackerEra> = coroutineScope {
        val q = "creator:(\"$artist\") AND mediatype:audio AND (unreleased OR leak OR leaks OR leaked OR scrapped OR sessions OR demos OR snippets OR vault OR lost)"
        val search = getJson(
            "https://archive.org/advancedsearch.php?q=${q.encodeURLParameter()}&fl%5B%5D=identifier&fl%5B%5D=title&rows=$ARCHIVE_ITEMS&output=json",
        ) ?: return@coroutineScope emptyList()
        val docs = search.jsonObject["response"]?.jsonObject?.get("docs")?.jsonArray.orEmpty().mapNotNull { it as? JsonObject }
            .filter { d -> (d["title"] as? JsonPrimitive)?.contentOrNull?.let { ARCHIVE_SKIP.containsMatchIn(it) } != true }
        val gate = Semaphore(4)
        docs.map { d ->
            async {
                val id = (d["identifier"] as? JsonPrimitive)?.contentOrNull ?: return@async null
                val title = (d["title"] as? JsonPrimitive)?.contentOrNull ?: id
                gate.withPermit { runCatching { archiveItem(id, title, artist) }.onFailure { if (it is CancellationException) throw it }.getOrNull() }
            }
        }.awaitAll().filterNotNull().filter { it.songs.isNotEmpty() }
    }

    private suspend fun archiveItem(id: String, title: String, artist: String): TrackerEra? {
        val meta = getJson("https://archive.org/metadata/${id.encodeURLPathPart()}")?.jsonObject ?: return null
        val files = meta["files"]?.jsonArray.orEmpty().mapNotNull { it as? JsonObject }
        // One copy per song: the original upload, not archive.org's own derivative transcodes.
        val audio = files.filter { f ->
            val format = (f["format"] as? JsonPrimitive)?.contentOrNull.orEmpty()
            (f["source"] as? JsonPrimitive)?.contentOrNull == "original" && ARCHIVE_AUDIO.containsMatchIn(format)
        }
        val songs = audio.mapNotNull { f ->
            val file = (f["name"] as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null
            val songTitle = (f["title"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }
                ?: file.substringAfterLast('/').substringBeforeLast('.').replace(Regex("""^\s*\d+[\s.\-_]+"""), "")
            val seconds = (f["length"] as? JsonPrimitive)?.contentOrNull?.let { l -> l.toDoubleOrNull() ?: TrackerParser.parseLength(l) / 1000.0 } ?: 0.0
            TrackerSong(
                title = TrackerParser.cleanTitle(songTitle),
                artist = artist,
                era = "Archive · $title",
                durationMs = (seconds * 1000).toLong(),
                kind = "Full",
                links = listOf("https://archive.org/download/${id.encodeURLPathPart()}/${file.split('/').joinToString("/") { it.encodeURLPathPart() }}"),
                source = "archive.org",
            )
        }
        return TrackerEra("Archive · $title", "https://archive.org/services/img/${id.encodeURLPathPart()}", null, songs)
    }

    private suspend fun getJson(url: String) = withContext(Dispatchers.IO) {
        val response = http.get(url) { header(HttpHeaders.UserAgent, TrackerHosts.USER_AGENT) }
        if (response.status.value !in 200..299) return@withContext null
        json.parseToJsonElement(response.bodyAsText())
    }

    private inline fun <reified T> readCache(name: String): T? {
        val fs = fs ?: return null
        val path = cacheDir?.resolve(name) ?: return null
        return runCatching { if (fs.exists(path)) json.decodeFromString<T>(fs.read(path) { readUtf8() }) else null }.getOrNull()
    }

    private inline fun <reified T> writeCache(name: String, value: T) {
        val fs = fs ?: return
        val dir = cacheDir ?: return
        runCatching {
            fs.createDirectories(dir)
            val tmp = dir.resolve("$name.tmp")
            fs.write(tmp) { writeUtf8(json.encodeToString(value)) }
            fs.atomicMove(tmp, dir.resolve(name))
        }
    }

    companion object {
        private const val ARCHIVE_ITEMS = 40
        /** ArtistGrid's directory: `name,url,credit,links_work,updated,best`; `url` is the tracker ID. */
        private const val ARTISTS_CSV = "https://artists.artistgrid.cx/artists.csv"
        private val ARCHIVE_SKIP = Regex("""(?i)\b(?:ai|ai-g|podcast|episode|interview|instrumentals?|karaoke|live at|concert|reaction)\b""")
        private val ARCHIVE_AUDIO = Regex("""(?i)mp3|flac|wave|aiff|ogg|m4a|aac|apple lossless""")
        /** Not song trackers: info sheets, photos, warnings. */
        private val NOT_A_TRACKER = Regex("""(?i)\[info]|fit pics|do not use|larp|\bart\b tracker|template""")

        /** The pre-made catalogues: always shown, with their trackers known even when artistgrid.cx can't be read. */
        val CURATED = listOf(
            TrackerArtist("Kanye West", listOf("12nGHPPh5dVTfLuBLVQYzC3QgPxKfvp-jgCoNccvEasM", "1BE6mXto2cNvtzsTd6XVx8hKgXN_i27H8jq_ivfW_pwg")),
            TrackerArtist("Lil Uzi Vert", listOf("1zqqdIds1iwnx4lh29iF1IlraeuqfGhxH9qLNlWOnryo", "1MuPypaJqrTqVR3wtEEN0B4dvXHga9Z4Cb-GfXdY9IvU", "19jsHFFWjAvUGeGTWq6zFgtfJQBuHipmgZ0BoVhmo6pg")),
            TrackerArtist("Chief Keef", listOf("1oDE9gTnEG7ufPQIOMjLTegfI47qtgNCxngmxxHZL4qA")),
            TrackerArtist("Playboi Carti", listOf("1ivoRJskby8zykhH_szifY4a1HIQCTnVh6c2WfIfMbkM", "1Irtfvymu26CShYowLMMfD-rM0o9CJqE6-BBSlYsAaF4", "1f9EhsBIoZsrzzz-5KsVlDA-jo0yFDt8ccZHlCTyNDcE")),
            TrackerArtist("Kendrick Lamar", listOf("1i4OQglDHiiqMDthqfUFPutGmpZzK7n63LaoWApqhQXI")),
            TrackerArtist("Juice WRLD", listOf("1tD3ytt5wPx4zfcefXi5ATeYhIiDaugWjMS46nZrP568", "1TyFhO3zyaZ1EpMT224HslkAC7w5yrHQU3XA3k1iIYe8", "14iOJlHRgLj8CoiPv_n9uAms85ougSkSBUh7iNJVeNDs")),
            TrackerArtist("Travis Scott", listOf("1gJqbQrb3dIWF-PLMsKkNUrftpQb8zxsZFDAIpSvT5Fo")),
            TrackerArtist("Ken Carson", listOf("1OARID98xCqRaBr8gyQCvI3aD4jKQDGgtedyRaiP_pyo")),
            TrackerArtist("Destroy Lonely", listOf("1J16EyxHqZD4m0VZ6g6SoY_1GC21TU7P2kk9FeteSKvE", "1JR_1VvRntK0CTb4hWN_p5ubWNR2xJpN_U7Tu5I9KE0w")),
            TrackerArtist("Frank Ocean", listOf("franktracker.net")),
            TrackerArtist("Tyler, The Creator", listOf("tylertracker.net")),
            TrackerArtist("Drake", listOf("1v55XAPLzw1iuWxH1OQKajCIYPhW2BXcLoV4mXDZ55DI", "1VP0mGlfR_6nCDcq1S28JQgtbwKP9qzWFJY1R91meQso")),
            TrackerArtist("Future", listOf("13tFcw7Zw5YNoPJuU8kdFXmfi8ffPI7jY0sExPWgBtKY", "1oTBrP-LZFNFUpkGMako-W7LeN6k0zGn5iOTWZiJnG-A", "1KAFxqfqinvf-zGnglM1FgfIUnd1lzC6SmgxEYT-RYDI", "1HGv5U1Tf4HhEvVW0WNmGm0Q6BkRi37Gkhowz-OHJe40")),
            TrackerArtist("Young Thug", listOf("12zc2reK5y8XP6SQhv1ujQtiG9VpJy7yDWwDuE-S-wpc", "1RWeaWFGEeUfGrVqY4XX0CgMfjlPsM5KHqiKBb8wtXKQ")),
            TrackerArtist("XXXTENTACION", listOf("1vMEIba05N8zD2iSh_knAkAMzyrm9rtreu1NJeyNZj0I")),
            TrackerArtist("Lil Peep", listOf("1kF3KZUjtwiJxxP0GCXJ0VmX7bA2JdwnKa-j1GCaoeC8", "1hG4Qxb75FMQXiqTa-k393lv557zZ7zPT-lX4lUGT4NM", "1inLqHXfTLm5CPpEE2tUoTepm8CjUZ1UgB9iIEzurF5A", "1yZTHGMjtB3BDAK_Yz21Fk4nyHt8ZuUF1xVE9S1HwbRA")),
            TrackerArtist("Yeat", listOf("1FUzAZyTCgFTVxQ--qbCAS2bUk4dsAw6ASxwjURPHbyI")),
            TrackerArtist("Don Toliver", listOf("1qsO4SuzzB17d5orqbKWHsaQsRdk0lzTSF9rV2FwQf-Q", "1Xeoh2lXnO93BTFpwTH4IzZSfPHouC1wBdyUDx-Qamjs", "1yJsfK8jH1SyGCwM7iY1XRjrd4LgIqjAfIl50Qy_9o8Q")),
            TrackerArtist("Trippie Redd", listOf("1hZdGFBZmukWGH4IlnH0NJvphwEct2XEMJT_moTFhTvc", "1FNvDiC75Fv3wvYBt1SQ9JpF2D5SR-LpPzJg2X7xGYQQ")),
            TrackerArtist("Pop Smoke", listOf("1-Kd8molYeR1WpmWR81DqmSCGng3g-AVmZfgd752kh3M")),
            TrackerArtist("The Weeknd", listOf("1luU-KL_vKt72goUpSO2F0qMvXyqaT_q8VwYNjPeLgTg")),
            TrackerArtist("Lil Wayne", listOf("1CpQtbjAVFzwXF46IHxa6u_gzZGwcU0-M8cTRr8wNlvI")),
            TrackerArtist("Kid Cudi", listOf("1fj9HcbyLbu5NGwJzbl1lExQud3FNKv-JUU6NY4OKM9Y", "18kP6UsFxxLujX95QweZCwb0K5-J6b2KJHJpAFUbm2iM")),
            TrackerArtist("Gunna", listOf("1P_BA-CIy05lDl9j1H06awxNqvXYJcD-KeBPVdgTO7Eo")),
            TrackerArtist("NAV", listOf("1xiw-nyfRhizLuSa07FCv73yrMX0HgyhCuipTmcjKkvQ", "1No_p3kfh_2ecmmlO-XwtgGtgYxCv7rdde5KuCY0mTkY")),
            TrackerArtist("Rihanna", listOf("1HMqjw55sCPUGyI_UBc-JcO881FHzUTX08NvQY9oa61k", "1DKf6MBZ6KcKoKFH5Vnl1qc3CrPIiHey-EgOrpKpLZQo")),
        )

        /**
         * ArtistGrid lists alternates as "Playboi Carti [Alt #2]", "Kanye West (V3 Grailer)": each joins the artist it
         * names. A mirror of a site blossom reads directly (yetracker.net) is skipped.
         */
        internal fun groupArtists(entries: List<Pair<String, String>>): List<TrackerArtist> {
            val clean = entries.filter { (name, id) -> !NOT_A_TRACKER.containsMatchIn(name) && id != "yetracker.net" }
            val bases = clean.map { it.first }.toSet()
            fun base(name: String): String {
                var n = name.trim()
                while (true) {
                    val stripped = n.replace(Regex("""\s*[\[(][^\])]*[\])]\s*$"""), "").trim()
                    if (stripped == n || stripped.isEmpty()) return n
                    if (stripped in bases) return stripped
                    n = stripped
                }
            }
            val out = LinkedHashMap<String, MutableList<String>>()
            for ((name, id) in clean) out.getOrPut(base(name)) { mutableListOf() }.add(id)
            return out.map { (name, ids) -> TrackerArtist(name, ids.distinct()) }
        }

        /**
         * One song once: entries with a shared link, or the same name in the same era, are one song (the first
         * source's details win; links are joined). Eras keep the order they first appear in.
         */
        internal fun merge(sources: List<List<TrackerEra>>): List<TrackerEra> {
            val eras = LinkedHashMap<String, TrackerEra>() // songs filled in below
            val songs = HashMap<String, MutableList<TrackerSong>>()
            val slots = HashMap<String, Pair<String, Int>>() // a link or "era|name" → where that song sits
            for (source in sources) for (era in source) {
                val eraKey = norm(era.name)
                val known = eras[eraKey]
                eras[eraKey] = TrackerEra(known?.name ?: era.name, known?.artworkUrl ?: era.artworkUrl, known?.description ?: era.description, emptyList())
                val list = songs.getOrPut(eraKey) { mutableListOf() }
                for (s in era.songs) {
                    val keys = s.links.mapNotNull(::normalizeLink) + (eraKey + "|" + norm(s.title))
                    val slot = keys.firstNotNullOfOrNull { slots[it] }
                    if (slot == null) {
                        list += s
                        keys.forEach { slots.getOrPut(it) { eraKey to list.lastIndex } }
                    } else {
                        val target = songs.getValue(slot.first)
                        val cur = target[slot.second]
                        target[slot.second] = cur.copy(links = (cur.links + s.links).distinct(), durationMs = cur.durationMs.takeIf { it > 0 } ?: s.durationMs)
                        keys.forEach { slots.getOrPut(it) { slot } }
                    }
                }
            }
            return eras.mapNotNull { (key, era) -> songs[key]?.takeIf { it.isNotEmpty() }?.let { era.copy(songs = it.toList()) } }
        }

        private fun norm(s: String) = s.lowercase().replace(Regex("""[^\p{L}\p{N}\[\]]+"""), " ").trim()
        private fun cacheKey(name: String) = "catalog-" + name.lowercase().replace(Regex("""[^a-z0-9]+"""), "-").trim('-')

        /** (name, tracker ID) rows of the directory, minus trackers whose links are marked dead (`links_work` 0). */
        internal fun parseArtistsCsv(text: String): List<Pair<String, String>> {
            val rows = mutableListOf<List<String>>()
            var row = mutableListOf<String>()
            val field = StringBuilder()
            var quoted = false
            var i = 0
            while (i < text.length) {
                val c = text[i]
                when {
                    c == '"' && quoted && text.getOrNull(i + 1) == '"' -> { field.append('"'); i++ }
                    c == '"' -> quoted = !quoted
                    c == ',' && !quoted -> { row += field.toString(); field.clear() }
                    (c == '\n' || c == '\r') && !quoted -> {
                        if (c == '\r' && text.getOrNull(i + 1) == '\n') i++
                        row += field.toString(); field.clear(); rows += row; row = mutableListOf()
                    }
                    else -> field.append(c)
                }
                i++
            }
            if (field.isNotEmpty() || row.isNotEmpty()) { row += field.toString(); rows += row }
            val header = rows.firstOrNull()?.map { it.trim().removePrefix("\uFEFF") } ?: return emptyList()
            val name = header.indexOf("name")
            val url = header.indexOf("url")
            val works = header.indexOf("links_work")
            if (name < 0 || url < 0) return emptyList()
            return rows.drop(1).mapNotNull { r ->
                val n = r.getOrNull(name)?.trim().orEmpty()
                val id = r.getOrNull(url)?.trim().orEmpty()
                if (n.isEmpty() || id.isEmpty() || (works >= 0 && r.getOrNull(works)?.trim() == "0")) null else n to id
            }
        }
    }
}
