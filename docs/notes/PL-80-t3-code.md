# PL-80 — Spike T3 Code, Mac mini, 2026-12-05

Base : `25b937b502c1e81713fa8f3ad0adac74dc63250d` (`origin/main` après fetch).
CLI et serveur jetable démarré par le même binaire : T3 `v0.1.14-nightly.20261205.5748` ; version serveur indépendante non relevée. Protocole : numéro non vérifié. Codex CLI `0.174.0`, préflight uniquement ; Claude Code `2.1.337`, version uniquement, aucun lancement de fournisseur Claude.

| Question | Réponse | Preuve / limite |
|---|---|---|
| 1. Env et MCP de projet | untested | `t3 thread start --help` ne propose ni variable d’environnement par thread ni fichier MCP. Cela ne dit rien sur l’héritage depuis le serveur ou la lecture d’une config projet par le harnais. `codex login status` sous HOME et CODEX_HOME neufs (répertoire créé, sans `OPENAI_API_KEY`) : `Not logged in`. Aucun appel `join`, aucun prompt envoyé. |
| 2. Auth hôte / OAuth | yes pour lecture locale ; untested pour lancement et scopes minimaux | Sans OAuth interactif : `t3 project add --base-dir … …` a créé le projet ; `t3 thread list --base-dir … --project … --json` a rendu `[]` ; `t3 project remove --base-dir … …` a confirmé sa suppression. Cela ne prouve pas les scopes de `thread start`. `t3 auth --help` expose pairing et sessions bearer ; `t3 status --json` (projection non sensible) rapporte service supporté, non installé, version de service nulle, Connect et LAN désactivés ; ce n’est ni une sonde de disponibilité ni un inventaire de scopes. Le plan 11 décrit la route MCP OAuth avec réapprobation manuelle à 30 jours ; non rejouée. |
| 3. Supervisé | untested | `t3 thread start --help` ne propose aucun mode de permissions ; `--wait` documente un code 2 quand le run attend une réponse, sans établir qu’il s’agit d’une approbation T3. Le plan 11 documente Full access côté MCP comme mode sans supervision T3 ; ni ce mode ni les approbations propres au harnais n’ont été vérifiés. |
| 4. Stop Claude / rôle | untested | Fournisseur Claude exclu du spike. `t3 thread start --help` expose `--option` pour les options du modèle, pas les réglages du harnais par rôle. Aucun résultat sur le hook Stop sous Agent SDK. |
| 5. État / contrôle / redémarrage | yes pour lecture de liste ; no pour interrupt/stop dans cette CLI ; untested pour états et reprise | `t3 thread --help` ne liste que list/start/send/show ; send attend le tour suivant et n’interrompt rien. `show --help` expose `--json` ; `start --wait` documente 1 en échec et 2 en attente. Aucun thread pour vérifier working/waiting/done/failed, redémarrage serveur ou fermeture de l’app. Le plan 11 décrit stop via MCP, non testé. |
| 6. Compatibilité | untested | `t3 --version` identifie le build, pas le protocole. Client/serveur contemporains seulement ; ni politique de changement vérifiée ni second build testable sans sortir du périmètre local. |
| 7. Concurrence et worktrees | yes pour la présence de l’option ; untested en exécution | `t3 thread start --help` expose `--worktree <base>` et `--branch`. Chemin réel, responsabilité de création, parallélisme et surcoût mémoire non mesurés sans sessions authentifiées. |
| 8. Facturation | untested | `codex login status` : `Not logged in` dans le profil jetable ; aucun appel modèle, donc aucune preuve de facturation clé/abonnement. Plan 09 : distinguer choix explicite de facturation Codex et incertitude sur l’usage Claude unattended via abonnement/Agent SDK ; T3 ne tranche ni les conditions ni l’opt-in du propriétaire. |

## Inventaire et isolation

- Projet jetable `19ec940f-3beb-4e47-9381-79a37b426c4d` : créé et supprimé par CLI. Première tentative : `project add --json` refusé avant création, aucun identifiant. Serveurs jetables loopback (ports libres 52545 et 52605), HOME et base T3 temporaires, sorties serveur jetées, processus arrêtés et répertoires supprimés par le trap.
- Threads de test : **0**, aucun identifiant. Le préflight Codex est négatif ; reprendre les logins existants ou configurer une nouvelle authentification sort des contraintes de ce spike. Pas de daemon HBoard ni de port 7878 utilisé.
- Canari : **untested**, aucune preuve de non-fuite sur un trajet réel. Aucun canari injecté, donc aucune sortie ni aucun log de cette exécution n’a pu le recevoir de HBoard. Une preuve positive nécessite un `join` dans un thread jetable authentifié et une comparaison de ses sorties avec le canari, sans l’imprimer.

## Suite : serveur courant, fournisseur Cursor

Trois runs au total, tous `t3 thread start --provider cursor --model gpt-6.2-sol --option reasoning=low --wait --json <project> <message>` (projet positionnel, pas `--project` pour `start`). Aucun réglage global changé. Serveur courant : version indépendante et protocole non relevés.

| Projet jetable | Thread | Tâche et résultat |
|---|---|---|
| `ef1d00cc-e1bb-48be-bfd6-491cbc39e639` | [mcp:b6815e11-e15c-4367-8c80-73b34ec3d3d5](https://app.t3.codes/threads/15f077d9-b158-435e-96f1-ed7709f11cbd/mcp%3Ab6815e11-e15c-4367-8c80-73b34ec3d3d5) | Répondre `PL80_OK` ; `completed`. |
| `19cc9600-bc83-470e-b75b-c7ad48712f0c` | [mcp:c8eba8a7-1bd6-4d97-a096-06f02d3edf97](https://app.t3.codes/threads/15f077d9-b158-435e-96f1-ed7709f11cbd/mcp%3Ac8eba8a7-1bd6-4d97-a096-06f02d3edf97) | Appeler `join` une fois ; run `completed`, appel HBoard `bad_token`. |
| `19cc9600-bc83-470e-b75b-c7ad48712f0c` | [mcp:a51a52a4-82f4-4078-9b90-974265dc4168](https://app.t3.codes/threads/15f077d9-b158-435e-96f1-ed7709f11cbd/mcp%3Aa51a52a4-82f4-4078-9b90-974265dc4168) | Répondre `PL80_WORKTREE_OK` avec `--worktree HEAD --branch pl80-disposable-probe` ; `completed`. |

| Question | Résultat actualisé |
|---|---|
| 1 | **yes** pour `.cursor/mcp.json` : le daemon jetable sur `127.0.0.1:53928` a reçu `join`. **no** pour une authentification réussie avec le seul env du client `t3` : config `${env:HBOARD_TOKEN}`, réponse `bad_token`. Le canari n’était pas un jeton enrôlé : ce résultat ne distingue pas une variable absente, une interpolation non prise en charge ou un jeton transmis mais invalide. |
| 2 | **yes** pour `start` avec CLI hôte sans étape OAuth T3 ; l’instance Cursor était déjà utilisable sur le serveur courant. Scopes minimaux toujours **untested**. |
| 3 | **yes** pour terminer sans approbation sur ces tâches triviales : `list --json` retourne `runtimeMode: full-access`. Mode Supervised et blocage démontré **untested** : `start --help` n’expose aucun sélecteur de mode et aucun réglage existant n’a été changé. |
| 5 | **yes** pour `completed` dans `start --wait --json` et `list --json`. La lecture concurrente a rendu `[]` avant création ; `working`, `waiting`, `failed`, `show` et la reprise après redémarrage restent **untested** (pas de redémarrage du serveur partagé). `interrupt`/`stop` toujours absents de la CLI. |
| 7 | **yes** pour deux runs chevauchants, dont un demandé en worktree : créations à `22:54:55.205Z` et `22:54:55.209Z`, dernières mises à jour à `22:55:05.189Z` et `22:55:02.014Z`. Chemins de travail réels non vérifiés. `ps -o rss= -p …` a mesuré 1360 et 144 KiB au démarrage des clients CLI, pas la mémoire des harnais ni le coût incrémental serveur. |
| 8 | **untested** pour clé vs abonnement : les résultats identifient l’instance `cursor` et le modèle, pas la source de facturation. Aucun réglage de compte consulté ni modifié. |

Canari : comparaison exacte en Python, depuis l’environnement uniquement, avant affichage des captures : `Canary absent from five captured outputs` (daemon, deux sorties `start`, deux sorties `list`). Pas une preuve pour les journaux internes du serveur partagé ni pour un `join` authentifié.
Les deux `t3 project remove --force <id>` ont confirmé la suppression ; cette option supprime aussi les threads du projet. Trap : arrêt du daemon jetable et suppression des répertoires temporaires.

## Recommandation

Garder `t3` comme candidat à côté d’`opencode`, sans déclarer PL-84 prêt pour le pilotage complet.
Préférer la CLI hôte pour lecture et lancement sans OAuth T3 ; vérifier encore les scopes minimaux.
N’exposer interrupt/stop qu’après preuve via une commande supportée ou via MCP OAuth ; ne pas assimiler `send` à un interrupt.
Épingler le build CLI testé ; ne pas le présenter comme une version de protocole.
Avant intégration, vérifier la livraison d’un jeton valide sans prompt, les approbations, la reprise et la facturation.
Laisser Stop/SDK et réglages par rôle non testés tant que l’exécution Claude est hors périmètre.
