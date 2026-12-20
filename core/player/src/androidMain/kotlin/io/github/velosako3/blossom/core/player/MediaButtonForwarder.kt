// SPDX-License-Identifier: AGPL-3.0-or-later
package io.github.velosako3.blossom.core.player

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.view.KeyEvent

/**
 * Declares blossom as a media-button app. Widget apps such as KWGT find music players by this receiver in the
 * manifest, and ignore apps without one even when their media session works.
 *
 * While blossom runs, the system sends media keys to the media session, not here. This only sees a key when no session
 * is active, and then acts only if a song is already loaded. It never starts [BlossomPlaybackService] itself: with the
 * app closed there is nothing to resume, and a started service that didn't go foreground would crash.
 */
class MediaButtonForwarder : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MEDIA_BUTTON) return
        val event = if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(Intent.EXTRA_KEY_EVENT, KeyEvent::class.java)
        } else {
            @Suppress("DEPRECATION") intent.getParcelableExtra<KeyEvent>(Intent.EXTRA_KEY_EVENT)
        }
        if (event?.action != KeyEvent.ACTION_DOWN) return
        val player = PlayerHolder.player ?: return
        val state = player.state.value
        if (state.current == null) return
        when (event.keyCode) {
            KeyEvent.KEYCODE_MEDIA_PLAY -> player.play()
            KeyEvent.KEYCODE_MEDIA_PAUSE -> player.pause()
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK -> if (state.isPlaying) player.pause() else player.play()
            KeyEvent.KEYCODE_MEDIA_NEXT -> player.next()
            KeyEvent.KEYCODE_MEDIA_PREVIOUS -> player.previous()
        }
    }
}
