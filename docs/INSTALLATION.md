# Installer LDC

LDC est gratuit. Téléchargez la dernière version sur la page des [releases](https://github.com/aizo-groove/ldc/releases/latest), rubrique **Assets**.

> **Pourquoi un avertissement au premier lancement ?**
> Pour qu'une application s'ouvre sans alerte, son éditeur doit payer un certificat à Apple et à Microsoft (environ 200 € par an au total). LDC ne l'a pas encore fait. L'avertissement signale seulement que l'éditeur n'est pas identifié : il ne dit pas que l'application est dangereuse. Le code de LDC est public et chaque version est compilée par GitHub à partir de ce code.

## macOS

1. **Choisissez le bon fichier.** Menu  → *À propos de ce Mac* :
   - « Puce Apple M1, M2… » : `LDC_<version>_aarch64.dmg`
   - « Processeur Intel » : `LDC_<version>_x64.dmg`
2. Ouvrez le `.dmg` et glissez **LDC** dans **Applications**.
3. Ouvrez LDC depuis le dossier Applications. macOS refuse une première fois : cliquez sur **Terminé**.
4. Ouvrez **Réglages Système → Confidentialité et sécurité**. En bas de la page, à côté de « LDC a été bloqué », cliquez sur **Ouvrir quand même**, puis confirmez avec votre mot de passe.

Ces étapes ne servent qu'une fois. Sur macOS 14 ou plus ancien, un clic droit sur LDC → **Ouvrir** → **Ouvrir** suffit.

**Si macOS indique que « LDC est endommagé »** : ouvrez l'application Terminal, collez la commande ci-dessous, validez avec Entrée, puis relancez LDC.

```bash
xattr -dr com.apple.quarantine /Applications/LDC.app
```

## Windows (10 et 11)

1. Téléchargez `LDC_<version>_x64-setup.exe`. Si le navigateur prévient que le fichier est peu téléchargé, choisissez **Conserver**.
2. Lancez le fichier. Si l'écran bleu « Windows a protégé votre ordinateur » apparaît, cliquez sur **Informations complémentaires**, puis **Exécuter quand même**.
3. Suivez l'assistant d'installation.

## Mises à jour

LDC vérifie lui-même les nouvelles versions et propose de les installer. Il n'y a rien à retélécharger, et aucun avertissement ne réapparaît.

## Où sont mes données ?

Toutes les données restent sur l'ordinateur, dans une base SQLite (`ldc.db`) :

| Système | Dossier |
|---|---|
| macOS | `~/Library/Application Support/com.aizogroove.ldc/` |
| Windows | `%APPDATA%\com.aizogroove.ldc\` |

Désinstaller LDC ne supprime pas ce dossier. Pensez à le sauvegarder régulièrement : en cas de contrôle fiscal, les données de caisse doivent être conservées 6 ans.

## Un problème ?

Depuis LDC : **Paramètres → À propos → Envoyer un retour**. Sinon, [ouvrez une issue](https://github.com/aizo-groove/ldc/issues).
