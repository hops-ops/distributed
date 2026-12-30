// Signed tokens for the setups in this directory, without dependencies.
//
//   node token.mjs hs256 user-0   for Hasura, Supabase and the Zero API server,
//                                 signed with the secret in HS256_SECRET
//   node token.mjs es256 user-0   for Convex
//   node token.mjs jwks           Convex's public key, as a data URI
//
// The ES256 key is created on first use in .keys/, which git ignores.
import {
  createHmac,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign,
} from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const directory = fileURLToPath(new URL(".keys/", import.meta.url));
const keyFile = `${directory}es256.pem`;

const base64url = (value) => Buffer.from(value).toString("base64url");

function claims(user) {
  const now = Math.floor(Date.now() / 1000);
  return {
    iss: "https://live-comparison.invalid",
    aud: "live-comparison",
    sub: user,
    iat: now,
    exp: now + 24 * 60 * 60,
    // Supabase switches to this Postgres role.
    role: "authenticated",
    "https://hasura.io/jwt/claims": {
      "x-hasura-default-role": "user",
      "x-hasura-allowed-roles": ["user"],
      "x-hasura-user-id": user,
    },
  };
}

function token(header, user, signature) {
  const input = `${base64url(JSON.stringify(header))}.${base64url(JSON.stringify(claims(user)))}`;
  return `${input}.${signature(input).toString("base64url")}`;
}

function es256Key() {
  if (!existsSync(keyFile)) {
    mkdirSync(directory, { recursive: true });
    const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
    const pem = privateKey.export({ type: "pkcs8", format: "pem" });
    writeFileSync(keyFile, pem, { mode: 0o600 });
  }
  return createPrivateKey(readFileSync(keyFile));
}

const [kind, user] = process.argv.slice(2);
if (kind === "hs256" && user && process.env.HS256_SECRET) {
  const hmac = (input) =>
    createHmac("sha256", process.env.HS256_SECRET).update(input).digest();
  console.log(token({ alg: "HS256", typ: "JWT" }, user, hmac));
} else if (kind === "es256" && user) {
  const key = es256Key();
  const ecdsa = (input) =>
    sign("sha256", Buffer.from(input), { key, dsaEncoding: "ieee-p1363" });
  console.log(token({ alg: "ES256", typ: "JWT", kid: "live" }, user, ecdsa));
} else if (kind === "jwks") {
  const jwk = createPublicKey(es256Key()).export({ format: "jwk" });
  const keys = [{ ...jwk, kid: "live", alg: "ES256", use: "sig" }];
  const encoded = Buffer.from(JSON.stringify({ keys })).toString("base64");
  console.log(`data:text/plain;charset=utf-8;base64,${encoded}`);
} else {
  console.error("usage: node token.mjs hs256|es256 <user>, or jwks (see the top of this file)");
  process.exit(1);
}
