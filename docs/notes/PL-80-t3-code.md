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

## Recommandation

Garder `t3` comme candidat à côté d’`opencode`, sans déclarer PL-84 prêt pour le pilotage complet.
Préférer la CLI hôte pour la lecture locale, sans OAuth ; vérifier `start` et les scopes séparément.
N’exposer interrupt/stop qu’après preuve via une commande supportée ou via MCP OAuth ; ne pas assimiler `send` à un interrupt.
Épingler le build CLI testé ; ne pas le présenter comme une version de protocole.
Avant intégration, vérifier env/MCP, canari, approbations, reprise, concurrence et facturation avec un profil jetable authentifié.
Laisser Stop/SDK et réglages par rôle non testés tant que l’exécution Claude est hors périmètre.
