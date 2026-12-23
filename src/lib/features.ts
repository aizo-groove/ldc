/**
 * Fonctionnalités activables à la compilation.
 *
 * `fido` : intégration de fidélité Fido, en pause tant que le contrat d'API
 * n'est pas stabilisé. Le code reste en place ; pour le réactiver en
 * développement : `VITE_FEATURE_FIDO=1 npm run tauri dev`.
 */
export const FEATURES = {
  fido: import.meta.env.VITE_FEATURE_FIDO === "1",
} as const;
