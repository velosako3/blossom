# Playback fix, song times, unreleased catalogue, lyrics, playlist organizing

Owner's request (2026-12-18): phone playback sometimes stops after long use; show song times; better lyrics for all
songs and for unreleased ones; organizing options in Library → Playlists; ready-made catalogues of every unreleased
song per artist (Ye, Uzi, Chief Keef, Carti, Kendrick, …), browsable by album (era) and as one list.

Owner's decisions:
- Times: elapsed/total on the mini player; songs with no length get one (tracker length, else the first play);
  playlist header shows the total running time.
- Unreleased sources: ArtistGrid trackers (`trackerapi.artistgrid.cx`, 600+ artists), yetracker.cc, archive.org,
  untitled.stream links, and anything else findable. A fan edit keeps its name with `[Yedit]` at the end.
- Lists show full songs only (OG File / Full / Tagged) by default; a Settings switch shows everything.
- Playlists section: folders, pin to top, sort, grid view, search, and more.

Research (2026-12-18, this machine):
- ArtistGrid `GET https://trackerapi.artistgrid.cx/sh/<sheet id or site>/` returns the tracker's main tab as
  `{name, eras:[{name, cover_art, description, tracks:[{name:{title,raw,credits}, notes, track_length,
  available_length, quality, links:[{url}], leak_date}]}]}`. Artist list: JSON-LD `ItemList` on artistgrid.cx.
- yetracker.cc `GET /api/tab/main` returns the same shape.
- Audio hosts: pillows.su `/f/<hash>` → `api.pillows.su/api/download/<hash>` (MP3, ranges); imgur.gg `/f/<id>` →
  `imgur.gg/api/file/<id>` (`cdnUrl`, `duration`); pixeldrain `/u/<id>` → `/api/file/<id>` (ranges);
  froste `/song/<id>/…` → `/song/<id>/download`; archive.org direct files; untitled.stream, YouTube links play
  through their own sources.
- unreleasedeverything.* does not resolve from here; exoshare answered 503.

## Steps

- [x] 1. Playback keeps going: a failed stream lookup (network blip) no longer leaves the player "playing" silence
      or crashes the app; offline/transient failures wait for the network and retry the same song; Android holds a
      wake lock while blossom means to play (the gap between songs had none).
- [x] 2. Song times: mini player elapsed/total; first play stores a missing length; playlist total length.
- [ ] 3. `source/trackers`: tracker parsing, host resolvers, `SourceKind.TRACKER`, catalogue per artist merged
      across trackers, archive.org search; Settings switch for non-full songs.
- [ ] 4. Unreleased UI: "Unreleased" in Library → Playlists; per-artist catalogue by era or as a list, search,
      play/shuffle, add to playlist; browse every ArtistGrid artist and add it.
- [ ] 5. Lyrics: tracker songs ask with the real artist and a clean title; uploads (untitled, SoundCloud, YouTube)
      find the artist from a table of known artists and aliases, not only Ye.
- [ ] 6. Playlist organizing: sort, pin, folders, grid/list, search, duplicate, play-all for a folder.
