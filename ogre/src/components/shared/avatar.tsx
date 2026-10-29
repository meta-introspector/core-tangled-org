import { gradientCss } from "../../../../web/src/lib/avatarGradient";
import { COLORS } from "./constants";

const isTangledAvatar = (url: URL): boolean =>
  url.hostname === "avatar.tangled.sh" ||
  url.hostname === "avatar-dev.tangled.org" ||
  ((url.hostname === "tangled.org" ||
    url.hostname.endsWith(".tangled.org") ||
    url.hostname.endsWith(".tangled.sh") ||
    url.hostname === "localhost" ||
    url.hostname === "127.0.0.1") &&
    url.pathname.startsWith("/avatar/"));

export function formatAvatarUrl(src?: string): string | undefined {
  if (!src || src.startsWith("data:")) return src;
  try {
    const url = new URL(src);
    if (isTangledAvatar(url) || url.searchParams.get("format") === "webp") {
      url.searchParams.set("format", "jpeg");
      return url.toString();
    }
  } catch {}
  return src;
}

// the did seeds the same gradient the web app draws under an avatar
export function avatarDid(src?: string): string | undefined {
  if (!src) return undefined;
  try {
    const url = new URL(src);
    const did = decodeURIComponent(url.pathname.split("/").pop() ?? "");
    if (isTangledAvatar(url) && did.startsWith("did:")) return did;
  } catch {}
  return undefined;
}

interface AvatarProps {
  src?: string;
  size?: number;
}

export function Avatar({ src, size = 64 }: AvatarProps) {
  const avatarSrc = formatAvatarUrl(src);
  const did = avatarDid(src);
  const ring = Math.max(2, Math.round(size / 32));
  const inner = size - ring * 2;

  return (
    <div
      style={{
        width: size,
        height: size,
        borderRadius: size / 2,
        padding: ring,
        display: "flex",
        backgroundColor: COLORS.avatarRing,
        boxShadow: `-${ring / 2}px ${ring}px 0 ${COLORS.avatarRingShadow}`,
      }}>
      <div
        style={{
          width: inner,
          height: inner,
          borderRadius: inner / 2,
          overflow: "hidden",
          display: "flex",
          backgroundColor: COLORS.surface,
          ...(did && { backgroundImage: gradientCss(did) }),
        }}>
        {avatarSrc ? (
          <img
            src={avatarSrc}
            width={inner}
            height={inner}
            style={{ objectFit: "cover" }}
          />
        ) : null}
      </div>
    </div>
  );
}
