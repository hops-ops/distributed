// @ts-nocheck
// Synth-6K v2 Exact 64-bit Clipped-Gaussian Log-Moment Normalizer Lambda_2(V, c)
// & 6x6 Covariance Recursion for Stage-2 Kahane Cascade (NEW-M3 exact schedule).

import { W } from './s6k-schema.js';

function erfcApprox(x) {
  const z = Math.abs(x);
  const t = 1.0 / (1.0 + 0.5 * z);
  const r = t * Math.exp(
    -z * z - 1.26551223 + t * (1.00002368 + t * (0.37409196 + t * (0.09678418 +
    t * (-0.18628806 + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587 +
    t * (-0.82215223 + t * 0.17087277))))))))
  );
  return x >= 0.0 ? r : 2.0 - r;
}

function stdNormCdf(x) {
  return 0.5 * erfcApprox(-x * Math.SQRT1_2);
}

export function clippedLogNormalizerLambda2(variance, clipC = 6.0) {
  const V = Math.max(0.0, variance);
  if (V <= 1e-12) return 0.0;
  const sig = Math.sqrt(V);
  const pTail = stdNormCdf(-clipC / sig);
  const pMid = Math.max(0.0, stdNormCdf(clipC / sig - 2.0 * sig) - stdNormCdf(-clipC / sig - 2.0 * sig));
  const e2u = Math.exp(-2.0 * clipC) * pTail + Math.exp(2.0 * V) * pMid + Math.exp(2.0 * clipC) * pTail;
  return 0.5 * Math.log(Math.max(e2u, 1e-30));
}

export function buildFineCascadeSchedule(pData) {
  let sigmaPar = new Float64Array(36);
  for (let l = 0; l < 6; l++) {
    sigmaPar[l * 6 + l] = Math.max(0.0, Math.min(2.2, pData[W.VAR_FINE_H + 18 + l]));
  }
  const perLevel = {};
  for (let j = 3; j >= 1; j--) {
    const j0 = j - 1;
    const alpha = Math.max(0.0, Math.min(1.0, pData[W.ALPHA_FINE + j0]));
    const A = new Float64Array(36);
    for (let l = 0; l < 6; l++) {
      for (let lp = 0; lp < 6; lp++) {
        A[l * 6 + lp] = (l === lp ? alpha : 0.0) + pData[W.DA_FINE + j0 * 36 + l * 6 + lp];
      }
    }
    const aScale = new Float32Array(6);
    const sigEta = new Float32Array(6);
    const lam2 = new Float32Array(6);
    const Aeff = new Float64Array(36);
    for (let l = 0; l < 6; l++) {
      const vTgt = Math.max(0.0, Math.min(2.2, pData[W.VAR_FINE_H + j0 * 6 + l]));
      let vPred = 0.0;
      for (let m = 0; m < 6; m++) {
        let s = 0.0;
        for (let n = 0; n < 6; n++) s += sigmaPar[m * 6 + n] * A[l * 6 + n];
        vPred += A[l * 6 + m] * s;
      }
      let g = 1.0;
      if (vPred > 0.98 * vTgt && vPred > 1e-12) {
        g = Math.sqrt((0.98 * vTgt) / vPred);
      }
      aScale[l] = g;
      for (let lp = 0; lp < 6; lp++) Aeff[l * 6 + lp] = g * A[l * 6 + lp];
      const rem = Math.max(0.0, vTgt - g * g * vPred);
      sigEta[l] = Math.sqrt(rem);
      lam2[l] = clippedLogNormalizerLambda2(vTgt, 2.2);
    }
    const sigmaCur = new Float64Array(36);
    for (let r = 0; r < 6; r++) {
      for (let c = 0; c < 6; c++) {
        let acc = 0.0;
        for (let m = 0; m < 6; m++) {
          let s = 0.0;
          for (let n = 0; n < 6; n++) s += sigmaPar[m * 6 + n] * Aeff[c * 6 + n];
          acc += Aeff[r * 6 + m] * s;
        }
        if (r === c) acc += sigEta[r] * sigEta[r];
        sigmaCur[r * 6 + c] = acc;
      }
    }
    perLevel[j] = { aScale, sigEta, lam2, sigmaCur: Float64Array.from(sigmaCur), Aeff: Float64Array.from(Aeff) };
    sigmaPar = sigmaCur;
  }
  return perLevel;
}

export function buildCoarseCascadeSchedule(pData) {
  const alpha = Math.max(0.0, Math.min(0.92, pData[W.ALPHA_COARSE]));
  const vPar = new Float64Array(6);
  const perJc = {};
  for (let jc = 5; jc >= 1; jc--) {
    const jGlob = 3 + jc;
    const aScale = new Float32Array(6);
    const sigEta = new Float32Array(6);
    const lam2 = new Float32Array(6);
    for (let l = 0; l < 6; l++) {
      const vTgt = Math.max(0.0, Math.min(1.5, jGlob === 4 ? pData[W.VAR_FINE_H + 18 + l] : pData[W.VAR_COARSE]));
      if (jc === 5) {
        aScale[l] = 0.0;
        sigEta[l] = Math.sqrt(vTgt);
      } else {
        const vPred = alpha * alpha * vPar[l];
        const g = (vPred > 0.98 * vTgt && vPred > 1e-12) ? Math.sqrt((0.98 * vTgt) / vPred) : 1.0;
        aScale[l] = g;
        sigEta[l] = Math.sqrt(Math.max(0.0, vTgt - g * g * vPred));
      }
      lam2[l] = clippedLogNormalizerLambda2(vTgt, 1.5);
      vPar[l] = vTgt;
    }
    perJc[jc] = { aScale, sigEta, lam2 };
  }
  return perJc;
}
