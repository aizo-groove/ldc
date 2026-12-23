import { useState } from "react";
import { Heart } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";

export const KOFI_URL = "https://ko-fi.com/aizogroove";

const KEY_COUNT = "ldc_cloture_count";
const KEY_NEVER = "ldc_donation_never";

/** Clôtures après lesquelles on propose de soutenir le projet : 1, 10, 50, puis toutes les 100. */
function isMilestone(n: number): boolean {
  return n === 1 || n === 10 || n === 50 || (n >= 100 && n % 100 === 0);
}

function read(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}

function write(key: string, value: string) {
  try { localStorage.setItem(key, value); } catch { /* stockage indisponible : sans conséquence */ }
}

/** À appeler après chaque clôture Z réussie. Renvoie le numéro de clôture local. */
export function recordClosure(): number {
  const n = (parseInt(read(KEY_COUNT) ?? "0", 10) || 0) + 1;
  write(KEY_COUNT, String(n));
  return n;
}

export function openKofi() {
  openUrl(KOFI_URL).catch(() => window.open(KOFI_URL, "_blank", "noopener"));
}

/**
 * Demande de soutien discrète, affichée sur l'écran de fin de clôture
 * à quelques étapes seulement (jamais en fenêtre surgissante).
 */
export function DonationCard({ closureNo }: { closureNo: number }) {
  const [hidden, setHidden] = useState(() => read(KEY_NEVER) === "true" || !isMilestone(closureNo));
  if (hidden) return null;

  const title = closureNo === 1 ? "Première clôture avec LDC" : `${closureNo}e clôture avec LDC`;

  return (
    <div className="bg-surface-container-low border border-outline-variant/20 rounded-2xl px-6 py-5 flex items-start gap-4">
      <Heart size={22} className="text-outline shrink-0 mt-0.5" />
      <div className="flex-1 space-y-3">
        <div>
          <p className="font-black text-sm text-on-surface">{title}</p>
          <p className="text-xs text-on-surface-variant leading-relaxed mt-1">
            LDC est gratuit, sans publicité ni abonnement. Les dons servent d'abord à faire
            signer l'application par Apple et Microsoft (environ 200 € par an), pour supprimer
            l'alerte à l'installation.
          </p>
        </div>
        <div className="flex items-center gap-4">
          <button
            onClick={openKofi}
            className="px-4 py-2 rounded-xl bg-primary text-on-primary text-xs font-black uppercase tracking-widest hover:opacity-90 active:scale-95 transition-all"
          >
            Soutenir sur Ko-fi
          </button>
          <button
            onClick={() => { write(KEY_NEVER, "true"); setHidden(true); }}
            className="text-[11px] text-outline hover:text-on-surface-variant transition-colors"
          >
            Ne plus afficher
          </button>
        </div>
      </div>
    </div>
  );
}
