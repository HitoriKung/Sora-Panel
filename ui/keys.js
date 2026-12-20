// Passkeys in the browser: turning what it gives into text and back.
import { post } from "./core.js";

const pack = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unpack = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
/** A passkey belongs to a name, so it needs HTTPS and an address that is not a bare IP. */
export const canKey = () => isSecureContext && !!window.PublicKeyCredential && !/^[\d.]+$|[:[]/.test(location.hostname);
const told = (x) => new Error({ NotAllowedError: "No passkey was used. Try again, or use your password.", InvalidStateError: "This device already has a passkey for this account.", SecurityError: "Passkeys do not work at this address." }[x.name] || x.message);

/** Sign in. The browser shows the passkeys it knows for this address. */
export async function useKey() {
  const q = await post("/passkey");
  let c;
  try { c = await navigator.credentials.get({ publicKey: { challenge: unpack(q.challenge), rpId: q.rp, userVerification: "required", timeout: 240000 } }); } catch (x) { throw told(x); }
  const r = c.response;
  return post("/passkey/enter", { id: c.id, client: pack(r.clientDataJSON), auth: pack(r.authenticatorData), sig: pack(r.signature) });
}
/** Make a passkey for the account that is signed in. */
export async function makeKey(current, name) {
  const q = await post("/me/passkeys/begin", { current });
  let c;
  try {
    c = await navigator.credentials.create({ publicKey: {
      challenge: unpack(q.challenge), rp: { id: q.rp, name: q.name }, user: { id: unpack(q.user.id), name: q.user.name, displayName: q.user.name },
      pubKeyCredParams: [-7, -8, -257].map((alg) => ({ type: "public-key", alg })), excludeCredentials: q.have.map((id) => ({ type: "public-key", id: unpack(id) })),
      authenticatorSelection: { residentKey: "required", requireResidentKey: true, userVerification: "required" }, attestation: "none", timeout: 240000,
    } });
  } catch (x) { throw told(x); }
  return post("/me/passkeys", { name, client: pack(c.response.clientDataJSON), attestation: pack(c.response.attestationObject) });
}
