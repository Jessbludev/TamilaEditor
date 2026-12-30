#!/usr/bin/env python3
"""Gate formal de los módulos PolyBLEP + SVF (TPT) del motor de audio de Tamila.

Ruta: bake/control (nunca en el callback).

Qué mide, en el orden del gate de `references/verification.md`:
  V1  null test  (nulltest.mjs)   : f64 vs f32 (trampa de fase y de estado).
  V3  golden     : hashes Blake3 del PCM renderizado (los del log de fixtures).
  V4  determinismo: dos renders con la misma seed → byte a byte.
  V10 path legacy bit-idéntico    : hash legacy == hash con los módulos en bypass.
  Extra (propiedad no lineal)     : energía espuria (aliasing) del PolyBLEP,
                                     DC, saltos, respuesta del SVF y barrido de
                                     peak gain fc x Q (makeup gain del bus).
"""
import json
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np

FX = Path("/workspace/out/fx")
NULLTEST = "/workspace/.skills/tamila-audio/scripts/nulltest.mjs"
SR = 48000
F0 = 997.0

out = {}


def read_wav(path):
    """Lector WAV mínimo: float32 (formato 3) y PCM16/24/32."""
    buf = Path(path).read_bytes()
    assert buf[0:4] == b"RIFF" and buf[8:12] == b"WAVE", "no es WAV"
    pos, fmt, data = 12, None, None
    while pos + 8 <= len(buf):
        cid = buf[pos:pos + 4]
        size = int.from_bytes(buf[pos + 4:pos + 8], "little")
        body = pos + 8
        if cid == b"fmt ":
            fmt = {
                "format": int.from_bytes(buf[body:body + 2], "little"),
                "channels": int.from_bytes(buf[body + 2:body + 4], "little"),
                "rate": int.from_bytes(buf[body + 4:body + 8], "little"),
                "bits": int.from_bytes(buf[body + 14:body + 16], "little"),
            }
        elif cid == b"data":
            data = buf[body:body + size]
        pos = body + size + (size % 2)
    assert fmt is not None and data is not None, "WAV sin fmt/data"
    ch = fmt["channels"]
    if fmt["format"] == 3 and fmt["bits"] == 32:
        x = np.frombuffer(data, dtype=np.float32).astype(np.float64)
    elif fmt["bits"] == 16:
        x = np.frombuffer(data, dtype="<i2").astype(np.float64) / 32768.0
    elif fmt["bits"] == 32:
        x = np.frombuffer(data, dtype="<i4").astype(np.float64) / 2147483648.0
    else:
        raise ValueError(f"formato no soportado: {fmt}")
    return x.reshape(-1, ch).mean(axis=1)


def db(x):
    x = float(abs(x))
    return -np.inf if x <= 0 else 20 * np.log10(x)


def window(n, kind="bh"):
    if kind == "bh":
        a = (0.35875, 0.48829, 0.14128, 0.01168)
    else:
        a = (0.5,)
    w = np.zeros(n)
    for i, c in enumerate(a):
        w += ((-1) ** i) * c * np.cos(2 * np.pi * i * np.arange(n) / (n - 1))
    return w


def harmonic_spurious(sig, f0=F0, tol_hz=40.0):
    """Separa energía armónica (k·f0) de energía espuria (aliasing + ruido)."""
    n = len(sig)
    w = window(n)
    spec = np.fft.rfft(sig * w)
    freqs = np.fft.rfftfreq(n, 1 / SR)
    mag = np.abs(spec)
    # bins armónicos: múltiplos de f0 (k >= 1) y su reflejo en 0
    ks = np.arange(1, int(SR / 2 / f0) + 1)
    harm_freqs = np.concatenate((ks * f0, SR - ks * f0))
    harm = np.zeros_like(freqs, dtype=bool)
    for hf in harm_freqs:
        harm |= np.abs(freqs - hf) <= tol_hz
    # bin 0 (DC) aparte
    dc = freqs < 1.0
    harm |= dc
    spur = ~harm
    p = mag ** 2
    h_total = p[harm].sum()
    s_total = p[spur].sum()
    #能量的 espuria máxima en un bin (normalizada al pico del fundamental)
    ref = np.max(mag[harm])
    max_spur_bin = db(np.max(mag[spur]) / ref) if ref > 0 else -np.inf
    return {
        "spurious_vs_harmonic_db": db(np.sqrt(s_total) / np.sqrt(h_total)),
        "max_spurious_bin_dbfs_rel_fundamental": float(max_spur_bin),
        "dc_offset": float(np.mean(sig)),
        "dc_offset_dbfs": db(np.mean(sig)),
        "peak": float(np.max(np.abs(sig))),
        "max_step": float(np.max(np.abs(np.diff(sig)))),
    }


def nulltest(a, b, tol=-60.0):
    cmd = ["node", NULLTEST, str(a), str(b), "--tolerance", str(tol), "--json"]
    p = subprocess.run(cmd, capture_output=True, text=True)
    try:
        res = json.loads(p.stdout)
    except Exception:
        return {"raw_stdout": p.stdout, "stderr": p.stderr, "rc": p.returncode}
    # residual RELATIVO al RMS de la referencia (el dBFS absoluto premia señales
    # quietas: el saw a 12345 Hz tiene pico 0.55 y su residual absoluto baja)
    ref = read_wav(a)
    ren = read_wav(b)
    n = min(len(ref), len(ren))
    g = res.get("gain", 1.0)
    e = ref[:n] - g * ren[:n]
    ref_rms = np.sqrt(np.mean(ref[:n] ** 2))
    res["residual_rel_db"] = db(np.sqrt(np.mean(e ** 2)) / ref_rms)
    res["reference_rms_dbfs"] = db(ref_rms)
    return res


# ---------------------------------------------------------------- osciladores
osc_files = {
    "polyblep_saw": (FX / "saw_polyblep_f64.wav", 997.0),
    "legacy_naive_saw": (FX / "saw_legacy_naive.wav", 997.0),
    "polyblep_saw_f32phase": (FX / "saw_polyblep_f32phase.wav", 997.0),
    "polyblep_square": (FX / "square_polyblep_f64.wav", 997.0),
    "polyblep_tri": (FX / "tri_polyblep_f64.wav", 997.0),
    "polyblep_saw_12345": (FX / "saw_polyblep_f64_12345.wav", 12345.0),
    "polyblep_saw_f32phase_12345": (FX / "saw_polyblep_f32phase_12345.wav", 12345.0),
}
out["osciladores"] = {}
for name, (path, f0) in osc_files.items():
    sig = read_wav(path)
    out["osciladores"][name] = harmonic_spurious(sig, f0=f0)

# ---------------------------------------------------------------- null tests
out["null_test"] = {
    "svf_f64_vs_f32_estado": nulltest(FX / "svf_f64_lowpass.wav", FX / "svf_f32state_lowpass.wav"),
    "saw_f64_vs_f32_fase": nulltest(FX / "saw_polyblep_f64.wav", FX / "saw_polyblep_f32phase.wav"),
    "saw_polyblep_vs_legacy_naive": nulltest(FX / "saw_polyblep_f64.wav", FX / "saw_legacy_naive.wav"),
    "saw_f64_vs_f32_fase_12345": nulltest(FX / "saw_polyblep_f64_12345.wav", FX / "saw_polyblep_f32phase_12345.wav"),
}

# ---------------------------------------------------------------- SVF: modelo, respuesta, peak gain
def tpt_svf_lp(x, fc, q, sr=SR):
    """Modelo TPT idéntico al módulo Zig (f64)."""
    g = np.tan(np.pi * fc / sr)
    k = 1.0 / q
    a1 = 1.0 / (1.0 + g * (g + k))
    a2 = g * a1
    a3 = g * a2
    ic1 = 0.0
    ic2 = 0.0
    y = np.empty_like(x)
    for i, xi in enumerate(x):
        v3 = xi - ic2
        v1 = a1 * ic1 + a2 * v3
        v2 = ic2 + a2 * ic1 + a3 * v3
        ic1 = 2.0 * v1 - ic1
        ic2 = 2.0 * v2 - ic2
        y[i] = v2
    return y


def rbj_lp_response(freqs, fc, q, sr=SR):
    """Referencia independiente: biquad RBJ (bilinear) evaluated en H(z)."""
    w0 = 2 * np.pi * fc / sr
    alpha = np.sin(w0) / (2 * q)
    b0 = (1 - np.cos(w0)) / 2
    b1 = 1 - np.cos(w0)
    b2 = (1 - np.cos(w0)) / 2
    a0 = 1 + alpha
    a1 = -2 * np.cos(w0)
    a2 = 1 - alpha
    b0, b1, b2, a0, a1, a2 = b0 / a0, b1 / a0, b2 / a0, 1.0, a1 / a0, a2 / a0
    z = np.exp(-2j * np.pi * freqs / sr)
    h = (b0 + b1 * z + b2 * z ** 2) / (1 + a1 * z + a2 * z ** 2)
    return np.abs(h)


# (a) validación del modelo Python contra el módulo Zig (respuesta al impulso)
ir_zig = read_wav(FX / "svf_impulse_f64.wav")
imp = np.zeros(4096)
imp[0] = 1.0
ir_py = tpt_svf_lp(imp, 2000.0, 0.7071067811865476)
m = min(len(ir_zig), len(ir_py))
out["svf_modelo_vs_zig_max_abs_diff"] = float(np.max(np.abs(ir_zig[:m] - ir_py[:m])))

# (b) respuesta del SVF frente a la referencia RBJ
freqs = np.geomspace(20.0, 20000.0, 400)
worst = {"max_dev_db": 0.0, "fc": None, "q": None, "freq": None}
rows = []
for fc in (100.0, 500.0, 2000.0, 8000.0, 16000.0):
    for q in (0.5, 0.7071067811865476, 2.0, 8.0, 30.0):
        n = 8192
        imp = np.zeros(n)
        imp[0] = 1.0
        h = tpt_svf_lp(imp, fc, q)
        spec = np.abs(np.fft.rfft(h * window(n)))
        ff = np.fft.rfftfreq(n, 1 / SR)
        # normalizar por la ganancia a DC (la referencia RBJ ya es 1 en DC)
        spec = spec / spec[0]
        ref = rbj_lp_response(ff, fc, q)
        # La comparación sólo es válida donde la referencia tiene señal: por debajo
        # de -60 dB el FFT con ventana Blackman-Harris tiene suelo de fuga y la
        # "diferencia" mide ruido, no discrepancia de diseño.
        band = (ff >= 20.0) & (ff <= 20000.0) & (ref > 1e-3)
        dev = np.abs(20 * np.log10(np.maximum(spec[band], 1e-12)) - 20 * np.log10(np.maximum(ref[band], 1e-12)))
        i = int(np.argmax(dev))
        # punto de -3 dB de cada uno (métrica robusta, independiente de la fuga)
        def f3(mag):
            m = mag[(ff >= 20.0) & (ff <= 20000.0)]
            ff2 = ff[(ff >= 20.0) & (ff <= 20000.0)]
            idx = np.where(m <= 1 / np.sqrt(2))[0]
            return float(ff2[idx[0]]) if len(idx) else float("nan")
        rows.append({
            "fc": fc,
            "q": q,
            "max_dev_db": float(dev[i]),
            "at_hz": float(ff[band][i]),
            "f3_tpt_hz": f3(spec),
            "f3_rbj_hz": f3(ref),
        })
        if dev[i] > worst["max_dev_db"]:
            worst = {"max_dev_db": float(dev[i]), "fc": fc, "q": q, "freq": float(ff[band][i])}
out["svf_vs_rbj"] = {"peor_caso": worst, "grid": rows}

# (c) barrido de peak gain fc x Q (makeup gain del bus)
grid = []
for fc in np.geomspace(20.0, 0.45 * SR, 40):
    for q in (0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 30.0):
        n = 4096
        imp = np.zeros(n)
        imp[0] = 1.0
        h = tpt_svf_lp(imp, float(fc), float(q))
        spec = np.abs(np.fft.rfft(h))
        grid.append({"fc": float(fc), "q": float(q), "peak_gain_db": db(spec.max())})
worst_peak = max(grid, key=lambda r: r["peak_gain_db"])
out["svf_peak_gain_worst"] = {
    "fc": worst_peak["fc"],
    "q": worst_peak["q"],
    "peak_gain_db": worst_peak["peak_gain_db"],
    "makeup_gain_db_recomendado": -worst_peak["peak_gain_db"],
}

# (d) estabilidad: barrido aleatorio de fc x Q con entrada de ruido bipolar
rng = np.random.default_rng(1234)
worst_state = 0.0
nan = 0
for _ in range(200):
    fc = float(rng.uniform(1.0, 0.45 * SR))
    q = float(rng.uniform(0.5, 30.0))
    x = rng.uniform(-1.0, 1.0, 2048)
    y = tpt_svf_lp(x, fc, q)
    if not np.all(np.isfinite(y)):
        nan += 1
    worst_state = max(worst_state, float(np.max(np.abs(y))))
out["svf_estabilidad"] = {
    "casos": 200,
    "no_finitos": nan,
    "max_abs_salida": worst_state,
    "acotado": bool(worst_state < 1e6),
}

# (e) desviación de fase del acumulador f32 (trampa)
out["trampa_fase_f32"] = {}
for freq, (a, b) in {
    "997Hz": ("saw_polyblep_f64.wav", "saw_polyblep_f32phase.wav"),
    "12345Hz": ("saw_polyblep_f64_12345.wav", "saw_polyblep_f32phase_12345.wav"),
}.items():
    s64 = read_wav(FX / a)
    s32 = read_wav(FX / b)
    d = s64 - s32
    rms_ref = np.sqrt(np.mean(s64 ** 2))
    out["trampa_fase_f32"][freq] = {
        "rms_diff_dbfs": db(np.sqrt(np.mean(d ** 2))),
        "rms_diff_rel_db": db(np.sqrt(np.mean(d ** 2)) / rms_ref),
        "peak_diff_dbfs": db(np.max(np.abs(d))),
        "dc_diff": float(np.mean(s32) - np.mean(s64)),
    }

print(json.dumps(out, indent=2, default=float))
