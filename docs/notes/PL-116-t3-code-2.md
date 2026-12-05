# PL-116 — Spike T3 Code, partie 2 (Mac mini, 2026-12-06)

Base : `117f044` (`origin/main` après `git fetch origin`). Client et processus serveur lancés avec le même `t3 v0.1.14-nightly.20261205.5748`. Préflight : `codex-cli 0.174.0`, Cursor Agent `2026.11.22-e9042b2`. Binaire HBoard disponible : `0.1.0 (3b8d43d-dirty, schema 13)`, version seulement.

| Question | Réponse | Preuve et limite |
|---|---|---|
| 1. Jeton HBoard valide | **untested** | Avec un HOME neuf et un environnement sans clés héritées, `codex login status` et `cursor-agent status` répondent `Not logged in` (codes 1 et 0 respectivement). Aucun harnais authentifié : ni `${env:HBOARD_TOKEN}` dans l’environnement serveur, ni interpolation alternative n’ont été exercées. `t3 thread start --help` ne documente pas d’option pour l’environnement ou la config MCP ; `--option` sélectionne des options du modèle. |
| 2. Interrupt/stop et auth | **yes** pour le challenge OAuth sur loopback ; **no** pour le bearer hôte testé ; **untested** pour interrupt/stop et l’échange de pairing | `POST /mcp` (`initialize`) retourne `401` et `WWW-Authenticate: Bearer resource_metadata=…/.well-known/oauth-protected-resource/mcp`. Les métadonnées de ressource et `/.well-known/oauth-authorization-server` répondent `200`. `t3 auth pairing create --scope orchestration:read --ttl 5m --json` réussit sans navigateur, mais émettre un code n’est pas l’échanger contre une session MCP. `t3 auth session issue --scope … --ttl 5m --json` réussit avec `expiresAt` à cinq minutes ; `/mcp` refuse ces bearers (`invalid_token`). Ni l’obligation d’un navigateur pour OAuth, ni la durée de la session **MCP** ne sont vérifiées. Aucun thread à interrompre. |
| 3. Supervisé | **untested** | Pas de sélecteur de mode dans `t3 thread start --help`. `--wait` documente 2 si une réponse est attendue, sans établir qu’il s’agit d’une approbation Supervisé. Pas de session MCP OAuth ni de fournisseur connecté pour observer le mode ou un blocage. |
| 4. États | **untested** | `thread list --help` et `thread show --help` exposent `--json`. `thread list --project <id> --json` après arrêt donne `No running T3 Code server uses … Start T3 Code, then retry.` Sans run ni thread, pas de capture de `working`, de l’attente, de l’arrêt, ni de l’échec par modèle inexistant. `completed` provient de PL-80, pas de ce spike ; aucun mapping stable validé. |
| 5. Scopes | **untested** pour les minima et les refus par opération | `t3 auth pairing create --help` expose `orchestration:read` et `orchestration:operate`. Chacun, testé séparément avec un bearer de `auth session issue`, obtient `401 invalid_token` sur `initialize`, avant tout test d’autorisation par outil. Ce n’est pas un refus pour scope insuffisant. |
| 6. Version | **yes** pour le build CLI ; **untested** pour version serveur indépendante, protocole et écart client/serveur | `t3 --version` donne le build ci-dessus. `t3 status --base-dir … --json` donne `service.installed=false`, `installedVersion=null` ; sa propre aide précise qu’il ne teste pas les connexions. Pas d’en-tête `Server` ni `MCP-Protocol-Version` sur le `401` ; le `2025-03-26` envoyé dans `initialize` n’a pas été négocié. Un seul build essayé. |
| 7. Redémarrage | **yes** pour le retour de l’endpoint ; **untested** pour les threads | Deux `t3 serve --base-dir … --host 127.0.0.1 --port <libre>` successifs sur la même base (49483, puis 49602) : `/` répond `200`, `/mcp` répond `401` une fois prêt. Aucun thread terminé ou en cours à relire. |
| 8. Facturation | **untested** | Les deux préflights sont déconnectés ; aucun appel modèle, aucune preuve abonnement/clé. |

## Inventaire et canari

- **0 thread** : aucun identifiant, aucun appel modèle, aucun lancement Claude. Aucun compte, réglage, projet ou serveur existant utilisé.
- Projets jetables `2c47b715-87f1-47af-80e3-ab97fc48853f` (essai de redémarrage) et `54437efa-d5fe-441e-8080-26dd51959f5c` (lecture CLI hors ligne), tous deux supprimés par `t3 project remove --force`. Sur le premier serveur (49186), `project add` a renvoyé `ServerAlreadyRunningError` (78) avant création ; le projet suivant a été créé avant le démarrage du serveur.
- Processus jetables arrêtés et HOME, bases et dépôts temporaires supprimés. Les sorties serveur ont été écartées ; les valeurs d’auth T3 capturées en mémoire n’ont pas été affichées. Aucun daemon HBoard lancé, aucun contact sur 7878 ou avec `~/.hboard`.
- **Preuve de non-fuite HBoard : untested.** Aucun `hboard enroll`, aucun jeton HBoard créé ou injecté faute de harnais authentifié. La comparaison exacte du jeton avec les fichiers de la base T3 et les sorties n’a donc pas été exécutée ; l’absence d’injection ne vaut pas preuve de non-fuite sur un trajet réel.

## Recommandation pour l’adaptateur

- Garder `t3 thread start/list/show --json` comme candidat local, sur un serveur joignable ; `send` n’est pas un interrupt.
- Pour l’arrêt, qualifier la route MCP OAuth ; ne pas substituer le bearer généré par `auth session issue`.
- Ne pas publier de mapping d’états au-delà de l’observation historique `completed`, ni déduire une approbation du seul code 2.
- Épingler le build testé pour les probes ; ne pas le présenter comme la version du protocole.
- Le propriétaire doit autoriser une connexion Cursor ou Codex dédiée sur un serveur jetable, avec source de facturation explicite, et l’approbation OAuth limitée à cet environnement si requise.
- Rejouer alors le vrai `enroll`/`join`, la comparaison exacte hors affichage, les scopes, Supervisé, l’arrêt et la reprise avant de déclarer PL-84 prêt. Aucun redémarrage du serveur du propriétaire n’est nécessaire.
