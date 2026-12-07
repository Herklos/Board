# PL-110 — Étude ACP, phase 1

Base `121b337`. Protocole stable ACP v1, JSON-RPC 2.0 sur stdio, documentation
consultée le 2026-12-07 : [transport](https://agentclientprotocol.com/protocol/v1/transports),
[initialisation](https://agentclientprotocol.com/protocol/v1/initialization),
[sessions](https://agentclientprotocol.com/protocol/v1/session-setup),
[tour et annulation](https://agentclientprotocol.com/protocol/v1/prompt-turn),
[permissions](https://agentclientprotocol.com/protocol/v1/tool-calls),
[fichiers](https://agentclientprotocol.com/protocol/v1/file-system),
[terminaux](https://agentclientprotocol.com/protocol/v1/terminals) et
[authentification](https://agentclientprotocol.com/protocol/v1/authentication).
Registre : [instantané public](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json),
schéma `1.0.0` le même jour. Les versions des agents ne sont pas la version ACP.

## Résultats

« Factice » prouve le comportement du montage, pas la conformité d'un fournisseur.
« Spec » signifie lecture seulement. La commande `probe` ci-dessous rejoue les
observations factices.

| Q | Verdict | Preuve et limite |
|---|---|---|
| 1 — Négociation | OUI | Factice : `probe` (`unsupported-version`, puis v1). Offre 2 → réponse 1, refus local si seul 2 est supporté ; offre 1 → réponse 1. Spec : l'agent choisit la version offerte si supportée, sinon sa dernière version supportée ; le client ne poursuit pas sur une version inconnue. |
| 2 — MCP stdio à la création | OUI | Factice : `probe`, assertion de `session/new`, réponse avec ID et invocation d'un script de substitution. Spec : `cwd` absolu, `mcpServers` tableau. L'élément stdio est ci-dessous. Le script ne parle pas MCP et ne lance pas `hboard` ; compatibilité de bout en bout NON TESTÉE. |
| 3 — Tour et états runner | OUI | Factice : `probe` observe `session/update`, `end_turn`, `cancelled` et une erreur JSON-RPC. Correspondance proposée, non intégrée : prompt en cours → `Working` ; décision pendante → `WaitingForHuman` ; retour à `Working` après réponse ; `end_turn` → `Done` si les critères du run sont atteints ; erreur/EOF inattendue → `Failed`. `refusal`, `max_tokens`, `max_turn_requests` et `cancelled` demandent une politique explicite ; ne pas assimiler toute réponse RPC réussie à `Done`. |
| 4 — Refus et attente humaine | OUI | Factice : `probe` sélectionne l'option offerte `reject_once`. Spec : choisir un `optionId` offert ; `cancelled` est distinct d'un refus. La demande inverse est pendante jusqu'à sa réponse ; l'attente humaine est un état local, pas une notification ACP. Attente réelle et comportement d'un agent sans option de refus NON TESTÉS ; ne jamais sélectionner un accord par défaut. |
| 5 — Annulation | OUI | Factice : `probe` envoie `session/cancel` sans ID, résout la permission pendante en `cancelled` puis reçoit `stopReason: cancelled` sur le prompt initial. Ne prouve ni arrêt du processus, ni arrêt de facturation, ni annulation d'effets déjà appliqués. |
| 6 — Rechargement après mort du processus | OUI | Factice : `probe` ferme et récolte le premier agent, puis un autre processus accepte `session/load` pour l'ID enregistré sur disque. Spec : `loadSession` est optionnel, et le chargement rejoue l'historique via des mises à jour ; le factice ne rejoue pas d'historique. Crash brutal, persistance réelle et récupération d'un tour interrompu NON TESTÉS. |
| 7 — Fichiers et terminal obligatoires ? | NON | Spec : les capacités omises sont non supportées (`fs.readTextFile`, `fs.writeTextFile`, `terminal` notamment). Factice : `probe` fonctionne avec `{}` ; il ne teste pas d'appel inverse interdit. Le client minimal doit quand même traiter les notifications et permissions et répondre proprement aux appels inconnus. L'absence de capacité ne bloque pas les propres outils de l'agent. |
| 8 — Authentification uniforme env/navigateur ? | NON | Factice : `probe` lit `authMethods` puis envoie `authenticate {methodId}` pour une méthode fictive. Spec : méthode `agent` par défaut, autres flux selon le type et les capacités, dont terminal si annoncé. Le protocole ne normalise pas le nom d'une variable fournisseur ni une connexion navigateur universelle. Variables réelles et navigateur NON TESTÉS. |
| 9 — Facturation par agent du registre | NON TESTÉ | La commande registre ci-dessous contrôle le schéma commun : aucun champ de facturation. Pour chaque entrée, le mode facturable reste non vérifié. OpenCode dépend du fournisseur/modèle configuré ; pour `claude-acp` et `codex-acp`, ne pas inférer accès, abonnement ou coût à partir de la présence au registre. Qualification séparée par agent, compte et modèle. |
| 10 — Crate Rust disponible ? | OUI | Métadonnées publiques : [`agent-client-protocol` 5.6.1](https://docs.rs/crate/agent-client-protocol/5.6.1/source/Cargo.toml.orig), [licence et empreinte](https://lib.rs/crates/agent-client-protocol). Apache-2.0, publication indexée le 2026-11-25 (indice de maintenance, pas une garantie). ~490 KB d'archive ; estimation lib.rs du graphe amorti ~11–20 MB (~3 MB compressés), pas le delta HBoard ou la taille binaire. Branches du graphe : derive → outillage de proc-macro, schema → sérialisation, Tokio/Tokio-util → runtime et utilitaires ; derive et schema sont déjà deux nouveaux paquets par rapport au lockfile HBoard. Delta transitif complet, MSRV effective et compilation NON TESTÉS. |
| 11 — Arrêt du processus possédé | OUI | Factice : `probe` (`shutdown`, `expiry`) ferme stdin et attend le code 0, puis sur un autre enfant dépasse 100 ms et tue/récolte uniquement son objet `Popen` (sortie −9). Aucun balayage des PID ni signal de groupe. Intégration runner et descendants réels NON TESTÉS. |
| 12 — Remplacer tous les adaptateurs maintenant ? | NON | La spec et `probe` soutiennent un transport commun, pas la parité produit. Tester OpenCode d'abord, puis qualifier `claude-acp` et `codex-acp` séparément. Garder `attach`, T3 natif et OpenCode natif tant que les fonctions requises n'ont pas d'équivalent vérifié : rattachement, contrôle natif, télémétrie, persistance, permissions et plafonds. |

Entrée exacte à passer dans `session/new.params.mcpServers` (placer le binaire
sur le PATH contrôlé ou utiliser son chemin absolu) :

```json
{"name":"hboard","command":"hboard","args":["mcp","--env-file","/absolute/private/shim.env"],"env":[]}
```

Le montage vérifie le même tableau avec `fixture.env` relatif pour l'assertion
de forme uniquement. Pas de secret dans `env` ni dans les arguments.

## Choix Rust

Pour PL-45, commencer par le sous-ensemble v1 stdio, sans nouveau paquet, avec
`serde_json` et les primitives de processus déjà disponibles. Ordre de grandeur
non mesuré : 300–500 lignes pour le transport typé minimal (bornage des lignes,
IDs, appels inverses, EOF, délais), 400–800 lignes pour l'intégration runner
(processus possédés, permissions, états, logs), plus 300–600 lignes de tests.
Ne comprend pas un terminal, un gestionnaire d'auth ou la spec entière.
Réexaminer le SDK si l'étendue grandit. Selon [DEPENDENCIES](../DEPENDENCIES.md),
documenter toute nouvelle sélection et ses arêtes/features, comparer au lockfile,
et ne pas introduire Tokio dans `hboard-core`. Ne pas confondre réutiliser Tokio
avec réutiliser les crates ACP ni activer des features instables sans besoin.

## Rejeu et périmètre

Le script Python est conservé hors dépôt. Recréer un dossier privé et y copier
le script conservé ; le HOME vide et le lancement sans environnement hérité
sont importants. La fixture utilise des tuyaux et aucun port.

```sh
d=$(mktemp -d /private/tmp/pl110.XXXXXX)
chmod 700 "$d"
mkdir -m 700 "$d/home"
cp "$PROBE_SOURCE" "$d/probe.py"
(cd "$d" && env -i PATH="$PATH" HOME="$d/home" python3 "$d/probe.py")
```

Résultat observé : `PASS`, enfants 50246, 50247, 50248 (script MCP), 50249,
tous terminés. Vérification publique du registre, indépendante du rejeu :

```sh
curl -fsSL https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json |
  python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["version"]); print(sorted(set().union(*(a.keys() for a in d["agents"])))); print([(a["id"],a["version"]) for a in d["agents"]])'
```

## Phase 2 — NON EXÉCUTÉE

Nécessite l'accord explicite du propriétaire et une clé qu'il fournit. Les
commandes suivantes sont un contrat de rejeu, pas des exécutables livrés par
cette étude. Avant exécution, préparer et vérifier hors dépôt `counting_proxy.py`
et `real_probe.py`, leurs interfaces ci-dessous, le tarif **et** un majorant de
coût par requête pour le modèle choisi. Fournir un `hboard` de test et un fichier
`shim.env` privé (0600) pointant uniquement vers un démon jetable sur un port
distinct. Vérifier la version OpenCode, la résolution du fournisseur et le
blocage des sorties réseau directes de l'enfant ; si une de ces conditions
manque, ne pas lancer. La clé doit être lisible par le proxy seul.

```sh
phase2=$(mktemp -d /private/tmp/pl110-real.XXXXXX)
chmod 700 "$phase2"
mkdir -m 700 "$phase2/home" "$phase2/project"
# Provisionner les fixtures approuvées, fichiers de politique et configuration
# OpenCode temporaire (baseURL du proxy, clé factice côté agent, modèle unique).
cd "$phase2" || exit 1
env -i PATH="$PATH" HOME="$phase2/home" python3 counting_proxy.py \
  --listen 127.0.0.1:0 --endpoint-file "$phase2/proxy.url" \
  --policy "$phase2/approved-limits.json" --key-file "$OWNER_KEY_FILE" \
  --ledger "$phase2/ledger.jsonl" -- \
  python3 real_probe.py --cwd "$phase2/project" \
    --isolated-config "$phase2/opencode.json" --proxy-url-file "$phase2/proxy.url" \
    --mcp-env-file "$phase2/shim.env" --deadline-seconds 60 \
    --scenarios initialize,new,mcp,permission,cancel,reload,shutdown,expiry \
    -- opencode acp
python3 real_probe.py --verify-ledger "$phase2/ledger.jsonl" \
  --policy "$phase2/approved-limits.json"
```

Le proxy doit réserver le majorant **avant** chaque transfert, y compris les
retries, et refuser si le modèle, la taille, les tokens ou le coût maximal
ne sont pas bornés ; un timeout ou une annulation ne libère pas la réservation
sans preuve. Tester d'abord le rejet sur un amont factice, notamment deux
requêtes concurrentes et un dépassement. Aucun agent réel, modèle, secret,
daemon ou appel payant utilisé en phase 1.
