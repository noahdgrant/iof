/** What a chosen file takes to be sent to the API. */

/** A file's bytes in base64. */
export const base64 = (file: File): Promise<string> =>
  new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error ?? new Error("the file can't be read"));
    // "data:application/wasm;base64,AGFz..."
    reader.onload = () => resolve((reader.result as string).replace(/^[^,]*,?/, ""));
    reader.readAsDataURL(file);
  });

/** A minisign public key is "Ed", an 8-byte ID of the maker's choosing and the 32 bytes of
 * the key itself. */
const HEADER = 10;
const LENGTH = 42;

/** The fingerprint of a publisher's key, as the server has it: the SHA-256 of its 32 key
 * bytes in hex. Nothing where `key` is not the line of a minisign.pub. The page is always
 * one the browser gives SHA-256 to, since the session's cookie needs https too. */
export async function fingerprint(key: string): Promise<string | undefined> {
  let decoded: string;
  try {
    decoded = atob(key.trim());
  } catch {
    return undefined;
  }
  if (decoded.length !== LENGTH || !decoded.startsWith("Ed")) return undefined;
  const bytes = Uint8Array.from(decoded.slice(HEADER), (character) => character.charCodeAt(0));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
