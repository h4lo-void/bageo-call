# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>
"""Makes the test sounds for crates/agent/src/ambience_user.rs: 11 s of
generated noise and tones (nothing recorded), one file per format.

    python3 -m venv venv && ./venv/bin/pip install soundfile numpy
    ./venv/bin/python make_samples.py
    afconvert -f m4af -d aac -b 16000 for-m4a.wav amb.m4a   # macOS
"""
import numpy as np
import soundfile as sf

SECS = 11.0


def room(rate, seed=7):
    n = int(rate * SECS)
    rng = np.random.default_rng(seed)
    t = np.arange(n) / rate
    noise = np.convolve(rng.standard_normal(n), np.ones(6) / 6, mode="same")
    swell = 0.6 + 0.4 * np.sin(2 * np.pi * 0.3 * t)
    tone = np.sin(2 * np.pi * 440 * t) + 0.5 * np.sin(2 * np.pi * 1250 * t)
    return (0.12 * noise * swell + 0.05 * tone).astype(np.float32)


def tones(rate):
    n = int(rate * SECS)
    t = np.arange(n) / rate
    swell = 0.6 + 0.4 * np.sin(2 * np.pi * 0.25 * t)
    return (0.2 * swell * (np.sin(2 * np.pi * 330 * t) + 0.5 * np.sin(2 * np.pi * 990 * t))).astype(np.float32)


sf.write("amb.mp3", room(16000), 16000, format="MP3", compression_level=0.99)
sf.write("amb.ogg", room(11025), 11025, format="OGG", subtype="VORBIS", compression_level=1.0)
sf.write("amb.opus", room(48000), 48000, format="OGG", subtype="OPUS", compression_level=1.0)
sf.write("amb.flac", tones(8000), 8000, format="FLAC", subtype="PCM_S8")
sf.write("for-m4a.wav", room(24000), 24000, format="WAV", subtype="PCM_16")
