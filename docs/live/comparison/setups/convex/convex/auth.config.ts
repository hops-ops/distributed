import type { AuthConfig } from "convex/server";

export default {
  providers: [
    {
      type: "customJwt",
      applicationID: "live-comparison",
      issuer: "https://live-comparison.invalid",
      // A data URI, so that no request leaves the machine: ../../token.mjs jwks
      jwks: process.env.JWKS_DATA_URI!,
      algorithm: "ES256",
    },
  ],
} satisfies AuthConfig;
