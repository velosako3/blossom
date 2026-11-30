// SPDX-License-Identifier: AGPL-3.0-or-later
@file:OptIn(ExperimentalForeignApi::class)

package io.github.velosako3.blossom.core.player

import io.github.velosako3.blossom.core.player.eq.EQ_BANDS_HZ
import io.github.velosako3.blossom.core.player.eq.EqSettings
import io.github.velosako3.blossom.core.player.eq.peakingBiquad
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.COpaquePointer
import kotlinx.cinterop.COpaquePointerVar
import kotlinx.cinterop.CPointerVar
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.FloatVar
import kotlinx.cinterop.StableRef
import kotlinx.cinterop.alloc
import kotlinx.cinterop.asStableRef
import kotlinx.cinterop.get
import kotlinx.cinterop.memScoped
import kotlinx.cinterop.pointed
import kotlinx.cinterop.ptr
import kotlinx.cinterop.reinterpret
import kotlinx.cinterop.set
import kotlinx.cinterop.staticCFunction
import kotlinx.cinterop.value
import platform.AVFoundation.AVAsset
import platform.AVFoundation.AVMediaTypeAudio
import platform.AVFoundation.AVMutableAudioMix
import platform.AVFoundation.AVMutableAudioMixInputParameters
import platform.AVFoundation.AVPlayerItem
import platform.AVFoundation.tracksWithMediaType
import platform.AVFoundation.asset
import platform.AVFoundation.audioMix
import platform.AVFoundation.setAudioMix
import platform.CoreAudioTypes.AudioBufferList
import platform.CoreAudioTypes.AudioStreamBasicDescription
import platform.CoreAudioTypes.kAudioFormatFlagIsFloat
import platform.CoreAudioTypes.kAudioFormatFlagIsNonInterleaved
import platform.CoreFoundation.CFRelease
import platform.CoreFoundation.kCFAllocatorDefault
import platform.MediaToolbox.MTAudioProcessingTapCallbacks
import platform.MediaToolbox.MTAudioProcessingTapCreate
import platform.MediaToolbox.MTAudioProcessingTapGetSourceAudio
import platform.MediaToolbox.MTAudioProcessingTapGetStorage
import platform.MediaToolbox.MTAudioProcessingTapRefVar
import platform.MediaToolbox.kMTAudioProcessingTapCallbacksVersion_0
import platform.MediaToolbox.kMTAudioProcessingTapCreationFlag_PostEffects
import platform.darwin.dispatch_async
import platform.darwin.dispatch_get_main_queue
import kotlin.concurrent.atomics.AtomicReference
import kotlin.math.pow

/**
 * The equalizer on iOS: AVPlayer has none, so an audio tap (MTAudioProcessingTap) runs ten peaking biquads at
 * blossom's bands ([EQ_BANDS_HZ], one octave apart) plus the preamp. The tap is attached to a song only once the
 * equalizer has been turned on; turned off, it passes audio through untouched.
 * Streams AVPlayer plays as HLS have no audio tracks to tap, so the equalizer can't reach them.
 */
internal class AvEqualizer {
    /** Coefficients for the current settings (b0, b1, b2, a1, a2 per band) and the linear preamp; null = bypass. */
    private class Curve(val sampleRate: Double, val coeffs: DoubleArray, val preamp: Float)

    private val settings = AtomicReference(EqSettings())
    private val curve = AtomicReference<Curve?>(null)
    private var sampleRate = 44_100.0
    private var channels = 2
    private var nonInterleavedFloat = false
    /** Filter memory (x1, x2, y1, y2) per channel and band; only the audio thread touches it. */
    private var memory = DoubleArray(0)
    private val self = StableRef.create(this) // lives as long as the engine (one per AVPlayer)
    var everEnabled = false
        private set

    fun set(s: EqSettings) {
        settings.store(s)
        if (s.enabled) everEnabled = true
        curve.store(if (s.enabled) build(s, sampleRate) else null)
    }

    private fun build(s: EqSettings, fs: Double): Curve {
        val c = DoubleArray(EQ_BANDS_HZ.size * 5)
        EQ_BANDS_HZ.forEachIndexed { i, f0 ->
            val db = s.gains.getOrElse(i) { 0f }.toDouble()
            // Bands at or above Nyquist (low sample rates) are left flat.
            if (f0 >= fs * 0.45 || db == 0.0) { c[i * 5] = 1.0; return@forEachIndexed }
            peakingBiquad(f0.toDouble(), db, fs, Q).copyInto(c, i * 5)
        }
        return Curve(fs, c, 10f.pow(s.preampDb / 20))
    }

    /** Attaches the tap to [item]'s audio track (once its tracks have loaded). */
    fun attach(item: AVPlayerItem) {
        val asset: AVAsset = item.asset
        asset.loadValuesAsynchronouslyForKeys(listOf("tracks")) {
            dispatch_async(dispatch_get_main_queue()) {
                val track = asset.tracksWithMediaType(AVMediaTypeAudio).firstOrNull() as? platform.AVFoundation.AVAssetTrack ?: return@dispatch_async
                val params = AVMutableAudioMixInputParameters.audioMixInputParametersWithTrack(track)
                memScoped {
                    val callbacks = alloc<MTAudioProcessingTapCallbacks>().apply {
                        version = kMTAudioProcessingTapCallbacksVersion_0
                        clientInfo = self.asCPointer()
                        init = staticCFunction(::tapInit)
                        finalize = null
                        prepare = staticCFunction(::tapPrepare)
                        unprepare = null
                        process = staticCFunction(::tapProcess)
                    }
                    val tap = alloc<MTAudioProcessingTapRefVar>()
                    if (MTAudioProcessingTapCreate(kCFAllocatorDefault, callbacks.ptr, kMTAudioProcessingTapCreationFlag_PostEffects, tap.ptr) != 0) return@memScoped
                    params.setAudioTapProcessor(tap.value)
                    tap.value?.let { CFRelease(it) } // the mix parameters keep their own reference
                }
                item.setAudioMix(AVMutableAudioMix().apply { setInputParameters(listOf(params)) })
            }
        }
    }

    internal fun prepare(format: AudioStreamBasicDescription) {
        sampleRate = format.mSampleRate
        channels = format.mChannelsPerFrame.toInt().coerceIn(1, 8)
        nonInterleavedFloat = format.mFormatFlags and kAudioFormatFlagIsFloat != 0u && format.mFormatFlags and kAudioFormatFlagIsNonInterleaved != 0u
        memory = DoubleArray(channels * EQ_BANDS_HZ.size * 4)
        curve.store(settings.load().takeIf { it.enabled }?.let { build(it, sampleRate) })
    }

    internal fun process(buffers: AudioBufferList) {
        val c = curve.load() ?: return
        if (!nonInterleavedFloat || c.sampleRate != sampleRate) return
        val m = memory
        val count = minOf(buffers.mNumberBuffers.toInt(), channels)
        for (ch in 0 until count) {
            val buffer = buffers.mBuffers[ch]
            val data: CPointer<FloatVar> = buffer.mData?.reinterpret() ?: continue
            val frames = (buffer.mDataByteSize / 4u).toInt()
            for (n in 0 until frames) {
                var x = data[n].toDouble() * c.preamp
                for (b in EQ_BANDS_HZ.indices) {
                    val k = b * 5
                    if (c.coeffs[k] == 1.0 && c.coeffs[k + 1] == 0.0) continue // flat band
                    val s = (ch * EQ_BANDS_HZ.size + b) * 4
                    val y = c.coeffs[k] * x + c.coeffs[k + 1] * m[s] + c.coeffs[k + 2] * m[s + 1] - c.coeffs[k + 3] * m[s + 2] - c.coeffs[k + 4] * m[s + 3]
                    m[s + 1] = m[s]; m[s] = x
                    m[s + 3] = m[s + 2]; m[s + 2] = y
                    x = y
                }
                data[n] = x.toFloat()
            }
        }
    }

    private companion object {
        /** Octave-wide bands. */
        const val Q = 1.41
    }
}

private fun eqOf(tap: platform.MediaToolbox.MTAudioProcessingTapRef?): AvEqualizer? =
    MTAudioProcessingTapGetStorage(tap)?.asStableRef<AvEqualizer>()?.get()

@Suppress("UNUSED_PARAMETER")
private fun tapInit(tap: platform.MediaToolbox.MTAudioProcessingTapRef?, clientInfo: COpaquePointer?, storageOut: CPointer<COpaquePointerVar>?) {
    storageOut?.pointed?.value = clientInfo
}

@Suppress("UNUSED_PARAMETER")
private fun tapPrepare(tap: platform.MediaToolbox.MTAudioProcessingTapRef?, maxFrames: platform.CoreMedia.CMItemCount, format: CPointer<AudioStreamBasicDescription>?) {
    format?.pointed?.let { eqOf(tap)?.prepare(it) }
}

@Suppress("UNUSED_PARAMETER")
private fun tapProcess(
    tap: platform.MediaToolbox.MTAudioProcessingTapRef?,
    frames: platform.CoreMedia.CMItemCount,
    flags: platform.MediaToolbox.MTAudioProcessingTapFlags,
    buffers: CPointer<AudioBufferList>?,
    framesOut: CPointer<platform.CoreMedia.CMItemCountVar>?,
    flagsOut: CPointer<platform.MediaToolbox.MTAudioProcessingTapFlagsVar>?,
) {
    if (MTAudioProcessingTapGetSourceAudio(tap, frames, buffers, flagsOut, null, framesOut) != 0) return
    buffers?.pointed?.let { eqOf(tap)?.process(it) }
}
