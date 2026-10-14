/-!
# Specifications for the moli-ported decision kernels

Each section states, in plain Lean over `Nat`, what the shipped Rust must do and what it
must never do. The specifications are written first and are not edited to fit the code:
`MoliProofs.lean` proves that the Aeneas extraction of `proof/extract_algebra.rs`
(which production calls through `src/html_extract.rs`) refines them.

No section imports the extraction, so a specification cannot be weakened by the code it
judges.
-/

namespace MoliSpec

/-! ## Robots exclusion (RFC 9309) -/

/-- What one robots.txt fetch produced. -/
inductive RobotsOutcome where
  /-- An HTTP response with this status code. -/
  | response (status : Nat)
  /-- No definitive answer: DNS, connect, TLS or timeout failure, or a refused destination. -/
  | unreachable
  /-- More redirects than the protocol allows. -/
  | redirectLimit
  deriving DecidableEq

/-- What the outcome permits on its origin. -/
inductive RobotsVerdict where
  /-- 2xx: the parsed rules decide. -/
  | rules
  /-- 4xx: nothing is restricted. -/
  | allowAll
  /-- Everything else: nothing may be fetched. -/
  | disallowAll
  deriving DecidableEq

/-- RFC 9309 2.3.1.1 (2xx), 2.3.1.3 (4xx), 2.3.1.4 (5xx and unreachable). A redirect
    chain past the limit is treated as unreachable, the stricter reading of 2.3.1.2. -/
def robotsVerdict : RobotsOutcome → RobotsVerdict
  | .response s =>
      if 200 ≤ s ∧ s ≤ 299 then .rules
      else if 400 ≤ s ∧ s ≤ 499 then .allowAll
      else .disallowAll
  | .unreachable => .disallowAll
  | .redirectLimit => .disallowAll

/-- A stored outcome may be reused only while the clock has not moved backwards and less
    than the lifetime has passed (RFC 9309 2.4). -/
def robotsReusable (stored now ttl : Nat) : Prop :=
  stored ≤ now ∧ now < stored + ttl

instance (stored now ttl : Nat) : Decidable (robotsReusable stored now ttl) := by
  unfold robotsReusable; exact inferInstance

/-! ### What is impossible -/

/-- A server error (or any status from 500 up) never permits a fetch. -/
theorem robots_server_error_disallows (s : Nat) (h1 : 500 ≤ s) :
    robotsVerdict (.response s) = .disallowAll := by
  have hr : ¬ (200 ≤ s ∧ s ≤ 299) := fun h => absurd (Nat.le_trans h1 h.2) (by decide)
  have ha : ¬ (400 ≤ s ∧ s ≤ 499) := fun h => absurd (Nat.le_trans h1 h.2) (by decide)
  show (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll) = _
  rw [if_neg hr, if_neg ha]

/-- No answer never permits a fetch. -/
theorem robots_unreachable_disallows :
    robotsVerdict .unreachable = .disallowAll := rfl

/-- Unrestricted access comes only from a 4xx response. -/
theorem robots_allow_all_only_from_4xx (o : RobotsOutcome) (h : robotsVerdict o = .allowAll) :
    ∃ s, o = .response s ∧ 400 ≤ s ∧ s ≤ 499 := by
  cases o with
  | response s =>
      change (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll)
        = .allowAll at h
      by_cases hr : 200 ≤ s ∧ s ≤ 299
      · rw [if_pos hr] at h; cases h
      · by_cases ha : 400 ≤ s ∧ s ≤ 499
        · exact ⟨s, rfl, ha⟩
        · rw [if_neg hr, if_neg ha] at h; cases h
  | unreachable => cases h
  | redirectLimit => cases h

/-- Rules are consulted only for a 2xx response. -/
theorem robots_rules_only_from_2xx (o : RobotsOutcome) (h : robotsVerdict o = .rules) :
    ∃ s, o = .response s ∧ 200 ≤ s ∧ s ≤ 299 := by
  cases o with
  | response s =>
      change (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll)
        = .rules at h
      by_cases hr : 200 ≤ s ∧ s ≤ 299
      · exact ⟨s, rfl, hr⟩
      · by_cases ha : 400 ≤ s ∧ s ≤ 499
        · rw [if_neg hr, if_pos ha] at h; cases h
        · rw [if_neg hr, if_neg ha] at h; cases h
  | unreachable => cases h
  | redirectLimit => cases h

/-- No stored outcome outlives its lifetime. -/
theorem robots_never_reused_past_ttl (stored now ttl : Nat) (h : stored + ttl ≤ now) :
    ¬ robotsReusable stored now ttl := by
  intro ⟨_, hlt⟩
  exact Nat.lt_irrefl now (Nat.lt_of_lt_of_le hlt h)

/-- A clock that ran backwards never revives an entry. -/
theorem robots_backwards_clock_not_reused (stored now ttl : Nat) (h : now < stored) :
    ¬ robotsReusable stored now ttl := by
  intro ⟨hle, _⟩
  exact Nat.lt_irrefl now (Nat.lt_of_lt_of_le h hle)

/-! ## Robots gate wiring: one origin, one route, one outcome (RFC 9309 2.3, 2.3.1, 2.4)

The verdict above judges one robots.txt outcome. This section states which outcome
judges a page request and how a proxied transfer becomes an outcome, so that the gate in
`NativeFetcher::fetch_inner` (`src/fetch.rs`), the crawl in `src/streaming_crawl.rs` and
`robots_allows` in `src/bin/webfold_mcp.rs` can be checked against it.

* RFC 9309 2.3: the rules of a service are at `/robots.txt` in the top-level path of
  its authority. The robots.txt location of a URL keeps its scheme, host and port and
  nothing else: no user information, no path, no query, no fragment.
* RFC 9309 2.3.1.2 and 2.4: the outcome of that fetch is kept for the initial authority
  (its origin) and reused for at most its lifetime.
* RFC 9309 2.3.1.4: "unreachable" is a property of the route the crawler used. A request
  sent through a proxy is judged by robots.txt fetched through that same proxy, and a
  direct request by robots.txt fetched directly. An outcome observed on one route never
  judges a request on another: a direct failure must not block a proxied crawl, and a
  direct success must not open a route whose own fetch failed. The cache key is
  therefore the origin together with the route.
* RFC 9110 15: a status code is three digits, 100 to 599. A proxied transfer denotes a
  response only when it completed and reported such a code; an incomplete transfer
  (whose truncated body could drop `Disallow` lines), a transfer with no status, or a
  `407 Proxy Authentication Required` (sent by the proxy, not the origin: RFC 9110
  15.5.8) is no definitive answer from the origin. A transport never reports a status
  it did not receive.
-/

namespace RobotsGate

/-! ### Locations -/

/-- A URL as webfold parses it, each component as its code points. `port` is the
    effective port (the scheme's default when the URL names none). -/
structure Url where
  scheme : List Nat
  userinfo : Option (List Nat)
  host : List Nat
  port : Nat
  path : List Nat
  query : Option (List Nat)
  fragment : Option (List Nat)

/-- `/robots.txt` as code points. -/
def robotsPath : List Nat := [47, 114, 111, 98, 111, 116, 115, 46, 116, 120, 116]

/-- RFC 9309 2.3: where the rules for `u` are fetched from. -/
def robotsLocation (u : Url) : Url :=
  { scheme := u.scheme, userinfo := none, host := u.host, port := u.port,
    path := robotsPath, query := none, fragment := none }

/-! ### Transfers -/

/-- What one proxied transfer of robots.txt denotes. `complete` is whether the whole
    response was received (curl exited 0); `code` is the final status the transfer
    reported (curl's `%{http_code}`, 0 when no response arrived). -/
def transferOutcome (complete : Bool) (code : Nat) : RobotsOutcome :=
  if complete = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407 then .response code
  else .unreachable

/-! ### The gate -/

/-- Whether an outcome's verdict lets a request through; `allowed` is what the parsed
    rules of a 2xx answer say about the request target. -/
def robotsPermits : RobotsVerdict → Bool → Bool
  | .rules, allowed => allowed
  | .allowAll, _ => true
  | .disallowAll, _ => false

/-- The route a request travels: direct, or through the proxy numbered `p`. -/
inductive Route where
  | direct
  | proxy (p : Nat)
  deriving DecidableEq

/-- One stored robots.txt outcome for an origin, observed on a route at `stored`. -/
structure RobotsEntry where
  origin : Nat
  route : Route
  stored : Nat
  outcome : RobotsOutcome

/-- The newest stored entry for `origin` on `route` (newest first). -/
def entryFor (origin : Nat) (route : Route) : List RobotsEntry → Option RobotsEntry
  | [] => none
  | e :: es => if e.origin = origin ∧ e.route = route then some e else entryFor origin route es

/-- The outcome that judges a request to `origin` on `route` at `now`: the stored one
    for that origin and route while it is reusable, otherwise a fresh fetch of
    robots.txt on that same route. `observe t r o` is what fetching robots.txt of
    origin `o` on route `r` at time `t` produces. -/
def governing (observe : Nat → Route → Nat → RobotsOutcome) (cache : List RobotsEntry)
    (origin : Nat) (route : Route) (now ttl : Nat) : RobotsOutcome :=
  match entryFor origin route cache with
  | some e => if robotsReusable e.stored now ttl then e.outcome else observe now route origin
  | none => observe now route origin

/-- Whether a page request is sent. `respect` is whether robots.txt is honoured for
    this request at all. -/
def robotsGate (respect : Bool) (observe : Nat → Route → Nat → RobotsOutcome)
    (cache : List RobotsEntry) (origin : Nat) (route : Route) (now ttl : Nat)
    (allowed : Bool) : Bool :=
  !respect || robotsPermits (robotsVerdict (governing observe cache origin route now ttl)) allowed

/-- Every stored entry is what its own route answered for its own origin when stored. -/
def Faithful (observe : Nat → Route → Nat → RobotsOutcome) (cache : List RobotsEntry) : Prop :=
  ∀ e, e ∈ cache → observe e.stored e.route e.origin = e.outcome

/-! ### What is impossible: locations -/

/-- The robots.txt location is `/robots.txt` with no query, fragment or credentials. -/
theorem robots_location_fields (u : Url) :
    (robotsLocation u).path = robotsPath ∧ (robotsLocation u).query = none ∧
      (robotsLocation u).fragment = none ∧ (robotsLocation u).userinfo = none :=
  ⟨rfl, rfl, rfl, rfl⟩

/-- The location depends only on the origin: a query, fragment, path or credentials
    on the page URL never change where the rules are read from. -/
theorem robots_location_origin_only (u v : Url) (hs : u.scheme = v.scheme)
    (hh : u.host = v.host) (hp : u.port = v.port) :
    robotsLocation u = robotsLocation v := by
  show Url.mk u.scheme none u.host u.port robotsPath none none =
    Url.mk v.scheme none v.host v.port robotsPath none none
  rw [hs, hh, hp]

/-- The location keeps the origin. -/
theorem robots_location_same_origin (u : Url) :
    (robotsLocation u).scheme = u.scheme ∧ (robotsLocation u).host = u.host ∧
      (robotsLocation u).port = u.port :=
  ⟨rfl, rfl, rfl⟩

/-! ### What is impossible: transfers -/

/-- An incomplete transfer never permits anything. -/
theorem transfer_incomplete_disallows (code : Nat) :
    robotsVerdict (transferOutcome false code) = .disallowAll := by
  have h : ¬ (false = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407) :=
    fun h => Bool.noConfusion h.1
  show robotsVerdict (if false = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407
    then RobotsOutcome.response code else RobotsOutcome.unreachable) = _
  rw [if_neg h]; rfl

/-- A transfer that reported no status (curl's `000`) never permits anything. -/
theorem transfer_no_status_disallows (complete : Bool) :
    robotsVerdict (transferOutcome complete 0) = .disallowAll := by
  have h : ¬ (complete = true ∧ 100 ≤ 0 ∧ 0 ≤ 599 ∧ 0 ≠ 407) :=
    fun h => absurd h.2.1 (by decide)
  show robotsVerdict (if complete = true ∧ 100 ≤ 0 ∧ 0 ≤ 599 ∧ 0 ≠ 407
    then RobotsOutcome.response 0 else RobotsOutcome.unreachable) = _
  rw [if_neg h]; rfl

/-- A proxy's own `407` is not the origin's "unavailable": it never allows everything. -/
theorem transfer_proxy_auth_disallows (complete : Bool) :
    robotsVerdict (transferOutcome complete 407) = .disallowAll := by
  have h : ¬ (complete = true ∧ 100 ≤ 407 ∧ 407 ≤ 599 ∧ 407 ≠ 407) :=
    fun h => h.2.2.2 rfl
  show robotsVerdict (if complete = true ∧ 100 ≤ 407 ∧ 407 ≤ 599 ∧ 407 ≠ 407
    then RobotsOutcome.response 407 else RobotsOutcome.unreachable) = _
  rw [if_neg h]; rfl

/-- A server error reported by a proxied transfer never permits anything. -/
theorem transfer_server_error_disallows (complete : Bool) (code : Nat) (h5 : 500 ≤ code) :
    robotsVerdict (transferOutcome complete code) = .disallowAll := by
  show robotsVerdict (if complete = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407
    then RobotsOutcome.response code else RobotsOutcome.unreachable) = _
  by_cases h : complete = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407
  · rw [if_pos h]; exact robots_server_error_disallows code h5
  · rw [if_neg h]; rfl

/-- A completed transfer with a real status denotes exactly that response. -/
theorem transfer_complete_response (code : Nat) (h1 : 100 ≤ code) (h2 : code ≤ 599)
    (h3 : code ≠ 407) : transferOutcome true code = .response code :=
  if_pos ⟨rfl, h1, h2, h3⟩

/-- Rules are applied to a proxied transfer only when it completed with a 2xx: a
    transport never invents a success. -/
theorem transfer_rules_only_from_complete_2xx (complete : Bool) (code : Nat)
    (h : robotsVerdict (transferOutcome complete code) = .rules) :
    complete = true ∧ 200 ≤ code ∧ code ≤ 299 := by
  by_cases hc : complete = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407
  · have e : transferOutcome complete code = .response code := if_pos hc
    rw [e] at h
    obtain ⟨s, hs, h2⟩ := robots_rules_only_from_2xx _ h
    injection hs with hs
    rw [← hs] at h2
    exact ⟨hc.1, h2⟩
  · have e : transferOutcome complete code = .unreachable := if_neg hc
    rw [e] at h; cases h

/-- Everything is allowed from a proxied transfer only when it completed with a 4xx
    other than the proxy's `407`. -/
theorem transfer_allow_all_only_from_complete_4xx (complete : Bool) (code : Nat)
    (h : robotsVerdict (transferOutcome complete code) = .allowAll) :
    complete = true ∧ 400 ≤ code ∧ code ≤ 499 ∧ code ≠ 407 := by
  by_cases hc : complete = true ∧ 100 ≤ code ∧ code ≤ 599 ∧ code ≠ 407
  · have e : transferOutcome complete code = .response code := if_pos hc
    rw [e] at h
    obtain ⟨s, hs, h2⟩ := robots_allow_all_only_from_4xx _ h
    injection hs with hs
    rw [← hs] at h2
    exact ⟨hc.1, h2.1, h2.2, hc.2.2.2⟩
  · have e : transferOutcome complete code = .unreachable := if_neg hc
    rw [e] at h; cases h

/-! ### What is impossible: the gate -/

/-- A disallow-all verdict lets nothing through, whatever the rules would say. -/
theorem robots_permits_disallow_all (allowed : Bool) :
    robotsPermits .disallowAll allowed = false := rfl

/-- A request passes only under allow-all, or under rules that allow it. -/
theorem robots_permits_cases (v : RobotsVerdict) (allowed : Bool)
    (h : robotsPermits v allowed = true) :
    v = .allowAll ∨ (v = .rules ∧ allowed = true) := by
  cases v with
  | rules => exact Or.inr ⟨rfl, h⟩
  | allowAll => exact Or.inl rfl
  | disallowAll => cases h

theorem entryFor_spec (origin : Nat) (route : Route) :
    ∀ (cache : List RobotsEntry) (e : RobotsEntry), entryFor origin route cache = some e →
      e ∈ cache ∧ e.origin = origin ∧ e.route = route
  | [], _, h => by cases h
  | x :: xs, e, h => by
      by_cases hx : x.origin = origin ∧ x.route = route
      · have h' : some x = some e := (if_pos hx : entryFor origin route (x :: xs) = some x) ▸ h
        injection h' with h'
        rw [← h']
        exact ⟨List.Mem.head xs, hx.1, hx.2⟩
      · have h' : entryFor origin route xs = some e :=
          (if_neg hx : entryFor origin route (x :: xs) = entryFor origin route xs) ▸ h
        obtain ⟨hm, ho, hr⟩ := entryFor_spec origin route xs e h'
        exact ⟨List.Mem.tail x hm, ho, hr⟩

/-- An entry stored for another route is never looked at. -/
theorem entryFor_other_route (origin : Nat) (route : Route) (e : RobotsEntry)
    (cache : List RobotsEntry) (he : e.route ≠ route) :
    entryFor origin route (e :: cache) = entryFor origin route cache :=
  if_neg (fun h => he h.2)

/-- The outcome that judges a request was observed on the request's own route, for its
    own origin, now or within its lifetime. -/
theorem robots_governing_observed_on_route (observe : Nat → Route → Nat → RobotsOutcome)
    (cache : List RobotsEntry) (origin : Nat) (route : Route) (now ttl : Nat)
    (hf : Faithful observe cache) :
    ∃ t, (t = now ∨ robotsReusable t now ttl) ∧
      governing observe cache origin route now ttl = observe t route origin := by
  unfold governing
  cases h : entryFor origin route cache with
  | none => exact ⟨now, Or.inl rfl, rfl⟩
  | some e =>
      obtain ⟨hm, ho, hr⟩ := entryFor_spec origin route cache e h
      by_cases hre : robotsReusable e.stored now ttl
      · refine ⟨e.stored, Or.inr hre, ?_⟩
        show (if robotsReusable e.stored now ttl then e.outcome
          else observe now route origin) = _
        rw [if_pos hre, ← ho, ← hr]
        exact (hf e hm).symm
      · refine ⟨now, Or.inl rfl, ?_⟩
        show (if robotsReusable e.stored now ttl then e.outcome
          else observe now route origin) = _
        rw [if_neg hre]

/-- The judging outcome is local to the route: an entry stored for another route, and
    whatever another route answers, never change it. -/
theorem governing_route_local (observe observe' : Nat → Route → Nat → RobotsOutcome)
    (cache : List RobotsEntry) (e : RobotsEntry) (origin : Nat) (route : Route)
    (now ttl : Nat) (he : e.route ≠ route)
    (hobs : ∀ t o, observe t route o = observe' t route o) :
    governing observe (e :: cache) origin route now ttl =
      governing observe' cache origin route now ttl := by
  unfold governing
  rw [entryFor_other_route origin route e cache he]
  cases entryFor origin route cache with
  | none => exact hobs now origin
  | some x =>
      show (if robotsReusable x.stored now ttl then x.outcome
          else observe now route origin) =
        (if robotsReusable x.stored now ttl then x.outcome
          else observe' now route origin)
      rw [hobs now origin]

/-- The gate is local to the route. -/
theorem robots_gate_route_local (respect : Bool)
    (observe observe' : Nat → Route → Nat → RobotsOutcome) (cache : List RobotsEntry)
    (e : RobotsEntry) (origin : Nat) (route : Route) (now ttl : Nat) (allowed : Bool)
    (he : e.route ≠ route) (hobs : ∀ t o, observe t route o = observe' t route o) :
    robotsGate respect observe (e :: cache) origin route now ttl allowed =
      robotsGate respect observe' cache origin route now ttl allowed := by
  unfold robotsGate
  rw [governing_route_local observe observe' cache e origin route now ttl he hobs]

/-- A route that never gives a permitting answer never lets a request through on that
    route, whatever any other route answered. -/
theorem robots_gate_silent_route_blocks (observe : Nat → Route → Nat → RobotsOutcome)
    (cache : List RobotsEntry) (origin : Nat) (route : Route) (now ttl : Nat)
    (allowed : Bool) (hf : Faithful observe cache)
    (hsilent : ∀ t, robotsVerdict (observe t route origin) = .disallowAll) :
    robotsGate true observe cache origin route now ttl allowed = false := by
  obtain ⟨t, _, ht⟩ := robots_governing_observed_on_route observe cache origin route now ttl hf
  unfold robotsGate
  rw [ht, hsilent t]
  rfl

theorem robots_verdict_4xx (s : Nat) (h : 400 ≤ s ∧ s ≤ 499) :
    robotsVerdict (.response s) = .allowAll := by
  have hr : ¬ (200 ≤ s ∧ s ≤ 299) :=
    fun h2 => absurd (Nat.le_trans h.1 h2.2) (by decide)
  show (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll) = _
  rw [if_neg hr, if_pos h]

/-- Defect (a) made impossible: an unreachable direct route, even one already stored,
    never blocks a proxied request whose own robots.txt fetch answered 4xx. -/
theorem robots_proxy_not_blocked_by_direct_failure
    (observe : Nat → Route → Nat → RobotsOutcome) (origin p now ttl : Nat)
    (allowed : Bool) (s : Nat) (h4 : 400 ≤ s ∧ s ≤ 499)
    (hproxy : observe now (.proxy p) origin = .response s) :
    robotsGate true observe [⟨origin, .direct, now, .unreachable⟩] origin (.proxy p)
      now ttl allowed = true := by
  rw [robots_gate_route_local true observe observe [] ⟨origin, .direct, now, .unreachable⟩
    origin (.proxy p) now ttl allowed (fun h => Route.noConfusion h) (fun _ _ => rfl)]
  unfold robotsGate
  show (!true || robotsPermits (robotsVerdict (observe now (.proxy p) origin)) allowed) = true
  rw [hproxy, robots_verdict_4xx s h4]
  rfl

/-- And the converse: a stored direct 4xx never opens a proxied request whose own
    robots.txt fetch failed. -/
theorem robots_direct_success_never_opens_proxy
    (observe : Nat → Route → Nat → RobotsOutcome) (origin p now ttl : Nat)
    (allowed : Bool) (s : Nat)
    (hproxy : observe now (.proxy p) origin = .unreachable) :
    robotsGate true observe [⟨origin, .direct, now, .response s⟩] origin (.proxy p)
      now ttl allowed = false := by
  rw [robots_gate_route_local true observe observe [] ⟨origin, .direct, now, .response s⟩
    origin (.proxy p) now ttl allowed (fun h => Route.noConfusion h) (fun _ _ => rfl)]
  unfold robotsGate
  show (!true || robotsPermits (robotsVerdict (observe now (.proxy p) origin)) allowed) = false
  rw [hproxy]
  rfl

end RobotsGate

/-! ## HTTP-date (RFC 9110 5.6.7) and freshness (RFC 9111 4.2)

An HTTP-date names an instant in one of three textual forms. The textual forms are
parsed by `src/http_cache/date.rs`; this section specifies the numeric decision the
parser makes once it has the fields: whether the fields name a real calendar instant,
which instant (Unix milliseconds), and which year an RFC 850 two-digit year denotes.
It then specifies the freshness arithmetic of RFC 9111 4.2 in milliseconds.

Scope notes, each a deliberate reading of the RFC text:
* The calendar is the proleptic Gregorian calendar (RFC 9110 5.6.7 defers to
  RFC 5322 3.3), with the Gregorian leap-year rule.
* `time-of-day` ranges over `00:00:00` to `23:59:60` (RFC 9110 5.6.7: "leap second").
  Like POSIX time, second 60 denotes the instant one second after second 59.
* Instants before 1970-01-01 are valid HTTP-dates but have no Unix-millisecond value;
  the field decision rejects them, and the freshness specification below says how a
  caller must treat such a value (an `Expires` is already expired; a `Date` must not be
  dropped, see `expiresAt`).
* Years above 9999 have no `4DIGIT` form, so no IMF-fixdate or asctime date carries
  one; an RFC 850 year is only resolved against a clock in years 1970 to 9999.
-/

/-! ### Axiom-free arithmetic

The core `Nat` division and subtraction lemmas carry `propext`; these are re-proved
from the definitions so that this file, and the refinement proofs that reuse them, stay
axiom-free. -/

namespace Arith

theorem sub_add_cancel : ∀ (n s : Nat), s ≤ n → n - s + s = n
  | _, 0, _ => rfl
  | 0, _ + 1, h => absurd h (Nat.not_succ_le_zero _)
  | n + 1, s + 1, h => by
      rw [Nat.succ_sub_succ, ← Nat.add_assoc, sub_add_cancel n s (Nat.le_of_succ_le_succ h)]

theorem add_sub_cancel : ∀ (a b : Nat), a + b - b = a
  | _, 0 => rfl
  | a, b + 1 => by rw [← Nat.add_assoc, Nat.succ_sub_succ]; exact add_sub_cancel a b

theorem sub_eq_zero_of_le : ∀ (a b : Nat), a ≤ b → a - b = 0
  | 0, b, _ => Nat.zero_sub b
  | _ + 1, 0, h => absurd h (Nat.not_succ_le_zero _)
  | a + 1, b + 1, h => by
      rw [Nat.succ_sub_succ]; exact sub_eq_zero_of_le a b (Nat.le_of_succ_le_succ h)

theorem succ_sub (a b : Nat) (h : b ≤ a) : a + 1 - b = a - b + 1 := by
  have e : a + 1 = a - b + 1 + b := by
    rw [Nat.add_right_comm, sub_add_cancel a b h]
  rw [e, add_sub_cancel]

theorem le_of_add_le_add_right : ∀ {a b : Nat} (c : Nat), a + c ≤ b + c → a ≤ b
  | _, _, 0, h => h
  | _, _, c + 1, h => le_of_add_le_add_right c (Nat.le_of_succ_le_succ h)

theorem sub_le_of_le_add {a b c : Nat} (h : a ≤ b + c) : a - c ≤ b := by
  cases Nat.le_total c a with
  | inl hca =>
      apply le_of_add_le_add_right c
      rw [sub_add_cancel a c hca]
      exact h
  | inr hac =>
      rw [sub_eq_zero_of_le a c hac]
      exact Nat.zero_le b

theorem go_div_mod (k : Nat) (hk : 0 < k) : ∀ (fuel x : Nat) (h₁ h₂ : x < fuel),
    k * Nat.div.go k hk fuel x h₁ + Nat.modCore.go k hk fuel x h₂ = x
  | 0, _, h, _ => absurd h (Nat.not_lt_zero _)
  | f + 1, x, h₁, h₂ => by
      rw [Nat.div.go.eq_def, Nat.modCore.go.eq_def]
      dsimp only
      by_cases hx : k ≤ x
      · rw [dif_pos hx, dif_pos hx, Nat.mul_succ, Nat.add_right_comm,
          go_div_mod k hk f (x - k) _ _]
        exact sub_add_cancel x k hx
      · rw [dif_neg hx, dif_neg hx, Nat.mul_zero, Nat.zero_add]

/-- Euclidean division, `Nat.div_add_mod` without `propext`. -/
theorem div_add_mod (n k : Nat) (hk : 0 < k) : k * (n / k) + n % k = n := by
  have hd : n / k = Nat.div.go k hk (n + 1) n (Nat.lt_succ_self n) := by
    show Nat.div n k = _
    rw [Nat.div.eq_def, dif_pos hk]
  cases n with
  | zero =>
      rw [hd, Nat.div.go.eq_def]
      dsimp only
      rw [dif_neg (Nat.not_le_of_gt hk), Nat.mul_zero]
      rfl
  | succ m =>
      by_cases hkn : k ≤ m + 1
      · have hm : (m + 1) % k = Nat.modCore.go k hk (m + 2) (m + 1) (Nat.lt_succ_self _) := by
          show Nat.mod (m + 1) k = _
          rw [Nat.mod.eq_def]
          show (if k ≤ m + 1 then Nat.modCore (m + 1) k else m + 1) = _
          rw [if_pos hkn, Nat.modCore.eq_def, dif_pos hk]
        rw [hd, hm]
        exact go_div_mod k hk _ _ _ _
      · have hm : (m + 1) % k = m + 1 := by
          show Nat.mod (m + 1) k = _
          rw [Nat.mod.eq_def]
          show (if k ≤ m + 1 then Nat.modCore (m + 1) k else m + 1) = _
          rw [if_neg hkn]
        rw [hd, hm, Nat.div.go.eq_def]
        dsimp only
        rw [dif_neg hkn, Nat.mul_zero, Nat.zero_add]

end Arith

/-! ### The calendar -/

/-- The Gregorian leap-year rule: every fourth year, except centuries not divisible
    by 400. -/
def isLeapYear (y : Nat) : Bool :=
  (y % 4 == 0 && y % 100 != 0) || y % 400 == 0

/-- Days in month `m` (1 = January) of year `y`; 0 when `m` names no month. -/
def monthLength (y : Nat) : Nat → Nat
  | 1 => 31
  | 2 => if isLeapYear y then 29 else 28
  | 3 => 31
  | 4 => 30
  | 5 => 31
  | 6 => 30
  | 7 => 31
  | 8 => 31
  | 9 => 30
  | 10 => 31
  | 11 => 30
  | 12 => 31
  | _ => 0

/-- Days in year `y`. -/
def yearLength (y : Nat) : Nat :=
  if isLeapYear y then 366 else 365

/-- Days from 1970-01-01 to 1 January of year `1970 + n`, one year at a time. -/
def daysToEpochYear : Nat → Nat
  | 0 => 0
  | n + 1 => daysToEpochYear n + yearLength (1970 + n)

/-- Days from 1970-01-01 to 1 January of year `y` (meaningful for `1970 ≤ y`). -/
def daysBeforeYear (y : Nat) : Nat :=
  daysToEpochYear (y - 1970)

/-- Days of year `y` before the first of month `m`, one month at a time. -/
def daysBeforeMonth (y : Nat) : Nat → Nat
  | 0 => 0
  | 1 => 0
  | m + 2 => daysBeforeMonth y (m + 1) + monthLength y (m + 1)

/-- The largest year with a `4DIGIT` form. -/
def maxYear : Nat := 9999

/-- Calendar fields naming a real day with a Unix-millisecond value. -/
def ValidDate (y m d : Nat) : Prop :=
  1970 ≤ y ∧ y ≤ maxYear ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ monthLength y m

instance (y m d : Nat) : Decidable (ValidDate y m d) :=
  inferInstanceAs (Decidable (1970 ≤ y ∧ y ≤ maxYear ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧
    d ≤ monthLength y m))

/-- RFC 9110 5.6.7 `time-of-day`: `00:00:00` to `23:59:60`. -/
def ValidTime (h mi s : Nat) : Prop :=
  h ≤ 23 ∧ mi ≤ 59 ∧ s ≤ 60

instance (h mi s : Nat) : Decidable (ValidTime h mi s) :=
  inferInstanceAs (Decidable (h ≤ 23 ∧ mi ≤ 59 ∧ s ≤ 60))

/-- Days from 1970-01-01 to `y`-`m`-`d`. -/
def daysFromCivil (y m d : Nat) : Nat :=
  daysBeforeYear y + daysBeforeMonth y m + (d - 1)

/-- The Unix-millisecond instant an HTTP-date's fields name, or `none` when they name
    no instant (or one before 1970 or after year 9999). -/
def httpDateMs (y m d h mi s : Nat) : Option Nat :=
  if ValidDate y m d ∧ ValidTime h mi s then
    some ((daysFromCivil y m d * 86400 + h * 3600 + mi * 60 + s) * 1000)
  else none

/-! ### The RFC 850 two-digit year

RFC 9110 5.6.7: "Recipients of a timestamp value in rfc850-date format, which uses a
two-digit year, MUST interpret a timestamp that appears to be more than 50 years in the
future as representing the most recent year in the past that had the same last two
digits." The resolved year is therefore the most recent year with those digits that is
not more than 50 years after the current year: the one year with those digits in the
window `now - 49 .. now + 50`. -/

/-- The year with last two digits `yy` in the window ending 50 years after `nowYear`. -/
def rfc850Year (nowYear yy : Nat) : Nat :=
  if yy ≤ (nowYear + 50) % 100 then 100 * ((nowYear + 50) / 100) + yy
  else 100 * ((nowYear + 50) / 100) + yy - 100

/-- `y` is the calendar year containing day `days` (days since 1970-01-01). -/
def IsCivilYear (y days : Nat) : Prop :=
  1970 ≤ y ∧ daysBeforeYear y ≤ days ∧ days < daysBeforeYear y + yearLength y

instance (y days : Nat) : Decidable (IsCivilYear y days) :=
  inferInstanceAs (Decidable (1970 ≤ y ∧ daysBeforeYear y ≤ days ∧
    days < daysBeforeYear y + yearLength y))

/-- The year an RFC 850 date with two-digit year `yy` denotes, at a clock whose day is
    `nowDays` and whose year the caller claims is `nowYear`. A claim that is not the
    civil year of `nowDays` resolves nothing. -/
def rfc850Resolve (yy nowYear nowDays : Nat) : Option Nat :=
  if yy ≤ 99 ∧ IsCivilYear nowYear nowDays ∧ nowYear ≤ maxYear then
    some (rfc850Year nowYear yy)
  else none

/-! ### Freshness (RFC 9111 4.2), in milliseconds

`now` is the instant the response was received. `date` is the parsed `Date` value
(`none` when absent or invalid: RFC 9110 6.6.1 lets the recipient use the receipt time);
`age` is the `Age` value. `maxAge` and `expires` are the first `max-age` directive and
the first `Expires` value (RFC 9111 4.2.1: with duplicates, the first occurrence is
used); an invalid `Expires` is an instant in the past (RFC 9111 5.3), represented by 0.
The request-to-response delay of 4.2.3 is not modelled: the age here is
`max(apparent_age, age_value)`. -/

/-- RFC 9111 4.2.3: the age of the response when it was received. -/
def responseAge (now : Nat) (date : Option Nat) (age : Nat) : Nat :=
  max (match date with | some d => now - d | none => 0) age

/-- RFC 9111 4.2.1: `max-age` wins; otherwise `Expires` minus `Date` (minus the receipt
    time when there is no `Date`); otherwise no explicit lifetime. -/
def freshnessLifetime (now : Nat) (maxAge expires date : Option Nat) : Option Nat :=
  match maxAge, expires with
  | some m, _ => some m
  | none, some e => some (e - date.getD now)
  | none, none => none

/-- The instant the response stops being fresh: fresh while
    `freshness_lifetime > current_age` (RFC 9111 4.2), where the current age grows from
    `responseAge` one millisecond per millisecond after `now`. -/
def expiresAt (now : Nat) (maxAge expires date : Option Nat) (age : Nat) : Option Nat :=
  (freshnessLifetime now maxAge expires date).map fun l => now + (l - responseAge now date age)

/-- A stored response must be validated unless the caller allows reuse and it has an
    expiry strictly after `now` (no heuristic freshness). -/
def isStale (expiry : Option Nat) (now : Nat) (force : Bool) : Bool :=
  force || match expiry with
    | none => true
    | some e => decide (e ≤ now)

/-! ### What is impossible: calendar -/

/-- The leap-year rule on its defining cases. -/
theorem leap_year_rule :
    isLeapYear 2000 = true ∧ isLeapYear 1900 = false ∧ isLeapYear 2024 = true ∧
      isLeapYear 2026 = false ∧ isLeapYear 2100 = false :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

theorem monthLength_le_31 (y : Nat) : ∀ m, monthLength y m ≤ 31
  | 0 => Nat.zero_le _
  | 1 => Nat.le_refl _
  | 2 => by
      show (if isLeapYear y then 29 else 28) ≤ 31
      cases isLeapYear y
      · exact (by decide : 28 ≤ 31)
      · exact (by decide : 29 ≤ 31)
  | 3 => Nat.le_refl _
  | 4 => (by decide : 30 ≤ 31)
  | 5 => Nat.le_refl _
  | 6 => (by decide : 30 ≤ 31)
  | 7 => Nat.le_refl _
  | 8 => Nat.le_refl _
  | 9 => (by decide : 30 ≤ 31)
  | 10 => Nat.le_refl _
  | 11 => (by decide : 30 ≤ 31)
  | 12 => Nat.le_refl _
  | _ + 13 => Nat.zero_le _

theorem monthLength_pos (y : Nat) : ∀ m, 1 ≤ m → m ≤ 12 → 1 ≤ monthLength y m
  | 0, h, _ => absurd h (by decide)
  | 1, _, _ => (by decide : 1 ≤ 31)
  | 2, _, _ => by
      show 1 ≤ (if isLeapYear y then 29 else 28)
      cases isLeapYear y
      · exact (by decide : 1 ≤ 28)
      · exact (by decide : 1 ≤ 29)
  | 3, _, _ => (by decide : 1 ≤ 31)
  | 4, _, _ => (by decide : 1 ≤ 30)
  | 5, _, _ => (by decide : 1 ≤ 31)
  | 6, _, _ => (by decide : 1 ≤ 30)
  | 7, _, _ => (by decide : 1 ≤ 31)
  | 8, _, _ => (by decide : 1 ≤ 31)
  | 9, _, _ => (by decide : 1 ≤ 30)
  | 10, _, _ => (by decide : 1 ≤ 31)
  | 11, _, _ => (by decide : 1 ≤ 30)
  | 12, _, _ => (by decide : 1 ≤ 31)
  | m + 13, _, h => absurd h (Nat.not_le_of_gt (Nat.lt_of_lt_of_le (by decide : 12 < 13)
      (Nat.le_add_left 13 m)))

private theorem httpDateMs_valid {y m d h mi s v : Nat} (hv : httpDateMs y m d h mi s = some v) :
    ValidDate y m d ∧ ValidTime h mi s := by
  unfold httpDateMs at hv
  by_cases c : ValidDate y m d ∧ ValidTime h mi s
  · exact c
  · rw [if_neg c] at hv; cases hv

/-- No instant comes from a month outside January to December. -/
theorem http_date_rejects_bad_month (y m d h mi s : Nat) (hm : m = 0 ∨ 12 < m) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨_, _, h1, h12, _⟩, _⟩ := httpDateMs_valid hv
      cases hm with
      | inl h0 => rw [h0] at h1; exact absurd h1 (by decide)
      | inr h13 => exact absurd h12 (Nat.not_le_of_gt h13)

/-- No instant comes from day 0 or a day past the end of its month (31 February, 31
    April, 29 February of a common year). -/
theorem http_date_rejects_bad_day (y m d h mi s : Nat) (hd : d = 0 ∨ monthLength y m < d) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨_, _, _, _, h1, hle⟩, _⟩ := httpDateMs_valid hv
      cases hd with
      | inl h0 => rw [h0] at h1; exact absurd h1 (by decide)
      | inr hgt => exact absurd hle (Nat.not_le_of_gt hgt)

/-- No instant comes from hour 24 or later, minute 60 or later, or second 61 or later. -/
theorem http_date_rejects_bad_time (y m d h mi s : Nat) (ht : 23 < h ∨ 59 < mi ∨ 60 < s) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨_, hh, hmi, hs⟩ := httpDateMs_valid hv
      cases ht with
      | inl a => exact absurd hh (Nat.not_le_of_gt a)
      | inr b =>
          cases b with
          | inl a => exact absurd hmi (Nat.not_le_of_gt a)
          | inr a => exact absurd hs (Nat.not_le_of_gt a)

/-- No Unix-millisecond instant comes from a year before 1970. -/
theorem http_date_rejects_pre_epoch (y m d h mi s : Nat) (hy : y < 1970) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨h1970, _⟩, _⟩ := httpDateMs_valid hv
      exact absurd h1970 (Nat.not_le_of_gt hy)

/-- 29 February names an instant only in a leap year. -/
theorem http_date_feb29_needs_leap_year (y h mi s v : Nat)
    (hv : httpDateMs y 2 29 h mi s = some v) : isLeapYear y = true := by
  have ⟨⟨_, _, _, _, _, hle⟩, _⟩ := httpDateMs_valid hv
  revert hle
  show 29 ≤ (if isLeapYear y then 29 else 28) → isLeapYear y = true
  cases isLeapYear y
  · intro hle; exact absurd hle (by decide)
  · intro _; rfl

/-- Every accepted date is a real calendar day and every accepted time a real
    time-of-day, and the instant is the one the fields name. -/
theorem http_date_some_iff (y m d h mi s v : Nat) :
    httpDateMs y m d h mi s = some v ↔ ValidDate y m d ∧ ValidTime h mi s ∧
      v = (daysFromCivil y m d * 86400 + h * 3600 + mi * 60 + s) * 1000 := by
  constructor
  · intro hv
    have hval := httpDateMs_valid hv
    unfold httpDateMs at hv
    rw [if_pos hval] at hv
    exact ⟨hval.1, hval.2, (Option.some.inj hv).symm⟩
  · intro ⟨hd, ht, hv⟩
    unfold httpDateMs
    rw [if_pos ⟨hd, ht⟩, hv]

/-- RFC 9110 5.6.7's example instant, the epoch, and the calendar's edge cases. -/
theorem http_date_examples :
    httpDateMs 1994 11 6 8 49 37 = some 784111777000 ∧
    httpDateMs 1970 1 1 0 0 0 = some 0 ∧
    httpDateMs 2015 10 21 7 28 0 = some 1445412480000 ∧
    httpDateMs 2000 2 29 0 0 0 = some 951782400000 ∧
    httpDateMs 2100 2 29 0 0 0 = none ∧
    httpDateMs 1994 2 31 8 49 37 = none ∧
    httpDateMs 1969 12 31 23 59 59 = none ∧
    httpDateMs 2016 12 31 23 59 60 = some 1483228800000 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### What the day count is: consecutive days are consecutive integers

With `daysFromCivil 1970 1 1 = 0`, these three steps determine `daysFromCivil` on every
valid date, so the day count is the calendar's and nothing else. -/

theorem days_epoch : daysFromCivil 1970 1 1 = 0 := rfl

theorem days_next_day (y m d : Nat) (hd : 1 ≤ d) :
    daysFromCivil y m (d + 1) = daysFromCivil y m d + 1 := by
  unfold daysFromCivil
  rw [Arith.add_sub_cancel, Nat.add_assoc (daysBeforeYear y + daysBeforeMonth y m) (d - 1) 1,
    Arith.sub_add_cancel d 1 hd]

theorem days_next_month (y m : Nat) (hm1 : 1 ≤ m) (hm2 : m < 12) :
    daysFromCivil y (m + 1) 1 = daysFromCivil y m (monthLength y m) + 1 := by
  have hpos := monthLength_pos y m hm1 (Nat.le_of_lt hm2)
  cases m with
  | zero => exact absurd hm1 (by decide)
  | succ k =>
      unfold daysFromCivil
      show daysBeforeYear y + (daysBeforeMonth y (k + 1) + monthLength y (k + 1)) + 0 = _
      rw [Nat.add_zero, Nat.add_assoc, Nat.add_assoc,
        Arith.sub_add_cancel _ 1 hpos]

theorem daysBeforeMonth_dec (y : Nat) : daysBeforeMonth y 12 + 31 = yearLength y := by
  have e : daysBeforeMonth y 12 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 +
      monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 +
      monthLength y 8 + monthLength y 9 + monthLength y 10 + monthLength y 11 := rfl
  have h2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, h2]
  unfold yearLength
  cases isLeapYear y <;> rfl

theorem daysBeforeYear_succ (y : Nat) (hy : 1970 ≤ y) :
    daysBeforeYear (y + 1) = daysBeforeYear y + yearLength y := by
  unfold daysBeforeYear
  rw [Arith.succ_sub y 1970 hy]
  show daysToEpochYear (y - 1970) + yearLength (1970 + (y - 1970)) = _
  rw [Nat.add_comm 1970 (y - 1970), Arith.sub_add_cancel y 1970 hy]

theorem days_next_year (y : Nat) (hy : 1970 ≤ y) :
    daysFromCivil (y + 1) 1 1 = daysFromCivil y 12 31 + 1 := by
  have a : daysBeforeMonth (y + 1) 1 = 0 := rfl
  have b : (1 : Nat) - 1 = 0 := rfl
  have c : (31 : Nat) - 1 + 1 = 31 := rfl
  unfold daysFromCivil
  rw [a, b, Nat.add_zero, Nat.add_zero, daysBeforeYear_succ y hy, ← daysBeforeMonth_dec y,
    Nat.add_assoc (daysBeforeYear y + daysBeforeMonth y 12) (31 - 1) 1, c, Nat.add_assoc]

theorem daysBeforeYear_mono (y : Nat) (hy : 1970 ≤ y) :
    ∀ j, daysBeforeYear y ≤ daysBeforeYear (y + j)
  | 0 => Nat.le_refl _
  | j + 1 => by
      show daysBeforeYear y ≤ daysBeforeYear (y + j + 1)
      rw [daysBeforeYear_succ (y + j) (Nat.le_trans hy (Nat.le_add_right y j))]
      exact Nat.le_trans (daysBeforeYear_mono y hy j) (Nat.le_add_right _ _)

private theorem civil_year_lt_absurd {y y' d : Nat} (h : IsCivilYear y d)
    (h' : IsCivilYear y' d) (hlt : y < y') : False := by
  have ⟨j, hj⟩ := Nat.le.dest hlt
  have hmono := daysBeforeYear_mono (y + 1) (Nat.le_succ_of_le h.1) j
  rw [hj, daysBeforeYear_succ y h.1] at hmono
  exact Nat.lt_irrefl d (Nat.lt_of_lt_of_le h.2.2 (Nat.le_trans hmono h'.2.1))

/-- A day lies in at most one calendar year, so a claimed current year is either the
    true one or rejected. -/
theorem civil_year_unique (y y' d : Nat) (h : IsCivilYear y d) (h' : IsCivilYear y' d) :
    y = y' := by
  cases Nat.lt_or_ge y y' with
  | inl hlt => exact absurd (civil_year_lt_absurd h h' hlt) id
  | inr hge =>
      cases Nat.eq_or_lt_of_le hge with
      | inl heq => exact heq.symm
      | inr hlt => exact absurd (civil_year_lt_absurd h' h hlt) id

/-! ### What is impossible: the two-digit year -/

private theorem window_shape (top q r yy : Nat) (hdm : 100 * q + r = top) (hr : r < 100)
    (hyy : yy ≤ 99) (htop : 100 ≤ top) :
    ∃ j, (if yy ≤ r then 100 * q + yy else 100 * q + yy - 100) = 100 * j + yy ∧
      100 * j + yy ≤ top ∧ top < 100 * j + yy + 100 := by
  subst hdm
  by_cases c : yy ≤ r
  · rw [if_pos c]
    refine ⟨q, rfl, Nat.add_le_add_left c _, ?_⟩
    rw [Nat.add_assoc]
    exact Nat.add_lt_add_left (Nat.lt_of_lt_of_le hr (Nat.le_add_left 100 yy)) _
  · rw [if_neg c]
    have hlt : r < yy := Nat.gt_of_not_le c
    cases q with
    | zero =>
        rw [Nat.mul_zero, Nat.zero_add] at htop
        exact absurd (Nat.lt_of_lt_of_le hr htop) (Nat.lt_irrefl _)
    | succ q =>
        have e : 100 * (q + 1) + yy - 100 = 100 * q + yy := by
          rw [Nat.mul_succ, Nat.add_right_comm, Arith.add_sub_cancel]
        refine ⟨q, e, ?_, ?_⟩
        · rw [Nat.mul_succ, Nat.add_assoc]
          exact Nat.add_le_add_left
            (Nat.le_trans (Nat.le_trans hyy (by decide)) (Nat.le_add_right 100 r)) _
        · rw [Nat.mul_succ, Nat.add_assoc, Nat.add_assoc, Nat.add_comm yy 100]
          exact Nat.add_lt_add_left (Nat.add_lt_add_left hlt 100) _

private theorem rfc850Year_shape (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    ∃ j, rfc850Year now yy = 100 * j + yy ∧ 100 * j + yy ≤ now + 50 ∧
      now + 50 < 100 * j + yy + 100 :=
  window_shape (now + 50) ((now + 50) / 100) ((now + 50) % 100) yy
    (Arith.div_add_mod (now + 50) 100 (by decide)) (Nat.mod_lt _ (by decide)) hyy
    (Nat.add_le_add_right hnow 50)

/-- The resolved year ends in the two digits that were written. -/
theorem rfc850_year_digits (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    ∃ k, rfc850Year now yy = 100 * k + yy :=
  let ⟨j, e, _, _⟩ := rfc850Year_shape now yy hyy hnow
  ⟨j, e⟩

/-- The resolved year is never more than 50 years in the future of now. -/
theorem rfc850_year_not_far_future (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    rfc850Year now yy ≤ now + 50 :=
  let ⟨_, e, hle, _⟩ := rfc850Year_shape now yy hyy hnow
  e ▸ hle

/-- The resolved year is never 50 or more years in the past of now. -/
theorem rfc850_year_within_century (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    now + 50 < rfc850Year now yy + 100 :=
  let ⟨_, e, _, hlt⟩ := rfc850Year_shape now yy hyy hnow
  e ▸ hlt

/-- The resolved year is the most recent year with those digits that is not more than
    50 years in the future: every such year is at most it. -/
theorem rfc850_year_most_recent (now yy k : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now)
    (hk : 100 * k + yy ≤ now + 50) : 100 * k + yy ≤ rfc850Year now yy := by
  have ⟨j, e, _, hlt⟩ := rfc850Year_shape now yy hyy hnow
  rw [e]
  cases Nat.lt_or_ge j k with
  | inl hjk =>
      have h1 : 100 * (j + 1) ≤ 100 * k := Nat.mul_le_mul_left 100 hjk
      rw [Nat.mul_succ] at h1
      have h2 : 100 * j + 100 + yy ≤ 100 * k + yy := Nat.add_le_add_right h1 yy
      rw [Nat.add_right_comm] at h2
      exact absurd (Nat.lt_of_lt_of_le hlt (Nat.le_trans h2 hk)) (Nat.lt_irrefl _)
  | inr hkj => exact Nat.add_le_add_right (Nat.mul_le_mul_left 100 hkj) yy

/-- There is exactly one year with those digits in the window, and it is the resolved
    one. -/
theorem rfc850_year_unique (now yy k : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now)
    (hle : 100 * k + yy ≤ now + 50) (hlt : now + 50 < 100 * k + yy + 100) :
    rfc850Year now yy = 100 * k + yy := by
  have ⟨j, e, hle', _⟩ := rfc850Year_shape now yy hyy hnow
  have upper := rfc850_year_most_recent now yy k hyy hnow hle
  rw [e] at upper ⊢
  apply Nat.le_antisymm _ upper
  cases Nat.lt_or_ge k j with
  | inl hkj =>
      have h1 : 100 * (k + 1) ≤ 100 * j := Nat.mul_le_mul_left 100 hkj
      rw [Nat.mul_succ] at h1
      have h2 : 100 * k + 100 + yy ≤ 100 * j + yy := Nat.add_le_add_right h1 yy
      rw [Nat.add_right_comm] at h2
      exact absurd (Nat.lt_of_lt_of_le hlt (Nat.le_trans h2 hle')) (Nat.lt_irrefl _)
  | inr hjk => exact Nat.add_le_add_right (Nat.mul_le_mul_left 100 hjk) yy

/-- The window at work. Under a 2026 clock `94` is 1994, `76` is 2076 and `77` (2077
    would be 51 years ahead) is 1977; under a 2030 clock `77` is 2077; under a 2090 clock
    `10` is 2110, not 2010, and under a 2050 clock `00` is 2100. -/
theorem rfc850_year_examples :
    rfc850Year 2026 94 = 1994 ∧ rfc850Year 2026 76 = 2076 ∧ rfc850Year 2026 77 = 1977 ∧
    rfc850Year 2030 77 = 2077 ∧ rfc850Year 2090 10 = 2110 ∧ rfc850Year 2050 0 = 2100 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

private theorem rfc850Resolve_some {yy ny nd y : Nat} (h : rfc850Resolve yy ny nd = some y) :
    (yy ≤ 99 ∧ IsCivilYear ny nd ∧ ny ≤ maxYear) ∧ rfc850Year ny yy = y := by
  unfold rfc850Resolve at h
  by_cases c : yy ≤ 99 ∧ IsCivilYear ny nd ∧ ny ≤ maxYear
  · rw [if_pos c] at h; exact ⟨c, Option.some.inj h⟩
  · rw [if_neg c] at h; cases h

/-- A resolved RFC 850 year comes only from a true current year, ends in the written
    digits, is never more than 50 years in the future, and is the most recent such
    year. -/
theorem rfc850_resolve_window (yy ny nd y : Nat) (h : rfc850Resolve yy ny nd = some y) :
    IsCivilYear ny nd ∧ (∃ k, y = 100 * k + yy) ∧ y ≤ ny + 50 ∧
      (∀ k, 100 * k + yy ≤ ny + 50 → 100 * k + yy ≤ y) := by
  have ⟨⟨hyy, hciv, _⟩, e⟩ := rfc850Resolve_some h
  have hnow : 50 ≤ ny := Nat.le_trans (by decide) hciv.1
  rw [← e]
  exact ⟨hciv, rfc850_year_digits ny yy hyy hnow, rfc850_year_not_far_future ny yy hyy hnow,
    fun k hk => rfc850_year_most_recent ny yy k hyy hnow hk⟩

/-- Two digits that are not two digits resolve nothing. -/
theorem rfc850_resolve_rejects_bad_digits (yy ny nd : Nat) (h : 99 < yy) :
    rfc850Resolve yy ny nd = none := by
  unfold rfc850Resolve
  exact if_neg (fun c => Nat.not_le_of_gt h c.1)

/-- A claimed current year that is not the civil year of the clock resolves nothing. -/
theorem rfc850_resolve_rejects_wrong_year (yy ny nd : Nat) (h : ¬ IsCivilYear ny nd) :
    rfc850Resolve yy ny nd = none := by
  unfold rfc850Resolve
  exact if_neg (fun c => h c.2.1)

/-! ### What is impossible: freshness -/

/-- No response stays fresh for longer than its freshness lifetime after receipt. -/
theorem expiry_within_lifetime (now age : Nat) (maxAge expires date : Option Nat) (x : Nat)
    (h : expiresAt now maxAge expires date age = some x) :
    ∃ l, freshnessLifetime now maxAge expires date = some l ∧ x ≤ now + l := by
  unfold expiresAt at h
  cases hl : freshnessLifetime now maxAge expires date with
  | none => rw [hl] at h; cases h
  | some l =>
      rw [hl] at h
      refine ⟨l, rfl, ?_⟩
      rw [← Option.some.inj h]
      exact Nat.add_le_add_left (Nat.sub_le l _) now

/-- A response at least as old as its lifetime is stale on receipt. -/
theorem expiry_old_response_stale (now age : Nat) (maxAge expires date : Option Nat) (l : Nat)
    (hl : freshnessLifetime now maxAge expires date = some l)
    (hold : l ≤ responseAge now date age) :
    expiresAt now maxAge expires date age = some now := by
  unfold expiresAt
  rw [hl]
  show some (now + (l - responseAge now date age)) = some now
  rw [Arith.sub_eq_zero_of_le _ _ hold]
  rfl

/-- `max-age` overrides `Expires` (RFC 9111 5.3). -/
theorem expiry_max_age_overrides_expires (now age m : Nat) (e e' date : Option Nat) :
    expiresAt now (some m) e date age = expiresAt now (some m) e' date age := rfl

/-- An invalid `Expires` (represented as 0) is already expired (RFC 9111 5.3). -/
theorem expiry_invalid_expires_expired (now age : Nat) (date : Option Nat) :
    expiresAt now none (some 0) date age = some now := by
  show some (now + (0 - date.getD now - responseAge now date age)) = some now
  rw [Nat.zero_sub, Nat.zero_sub]
  rfl

/-- `Expires` is relative to `Date`, and `Age` counts against it: a response dated
    10 s before receipt, expiring 60 s after its `Date`, with `Age: 20`, has 40 s left
    (not the 50 s an absolute reading of `Expires` would give). -/
theorem expiry_expires_counts_age :
    expiresAt 100000 none (some 150000) (some 90000) 20000 = some 140000 := rfl

/-- Without an explicit lifetime nothing is fresh (the cache has no heuristic
    freshness), and a forced validation is always stale. -/
theorem stale_without_lifetime (now : Nat) (force : Bool) : isStale none now force = true := by
  cases force <;> rfl

theorem stale_when_forced (e : Option Nat) (now : Nat) : isStale e now true = true := rfl

/-! ## WebMCP declarative tool calls (HTML forms; WebMCP declarative API)

A `<form toolname>` is a tool. Its parameters are the form's eligible controls grouped by
name (`src/webmcp/schema.rs`); a call is a JSON object, and `src/webmcp/tools.rs`
(`prepare_call`) with `src/webmcp/plan.rs` (`prepare_fill`) decides whether it is planned
and then applied (`src/webmcp/execute.rs`). This section states, over a model of the form,
which calls may be planned, and then what a planned call can never be: one that omits a
required parameter or leaves it missing, picks a value its control does not offer, names
a parameter the form does not have, or repeats a value of a multi-valued parameter.

The definitions follow the HTML Living Standard (anchors on html.spec.whatwg.org):
* `#attr-input-required`, `#attr-input-readonly` and the per-type "do not apply" lists
  of `#the-input-element`: `required` applies to text-like, numeric and temporal inputs,
  checkboxes, radio buttons, `select` and `textarea`, and not to hidden, range or color
  inputs; `readonly` applies only to text-like, numeric and temporal inputs and
  `textarea`. A readonly control is not editable by the user; `readonly` on any other
  control has no effect.
* `#concept-fe-disabled`: a control is disabled by its own `disabled` attribute or by a
  disabled `fieldset` ancestor (outside that fieldset's first `legend`). A disabled
  control is not editable and is never in the form's entry list
  (`#constructing-the-form-data-set`).
* `#concept-option-disabled`: an `option` is disabled by its own attribute or a disabled
  `optgroup` parent. The user cannot pick it and the entry list skips it, so it is not
  offered.
* `#suffering-from-being-missing`, per control: a text-like control or `textarea` whose
  value is empty; an unchecked checkbox; a radio group with no checked member; a `select`
  with no selected option, or whose only selected option is its placeholder label
  option (`#placeholder-label-option`). Each checkbox is required on its own, so a
  checkbox group is missing while any of its required members is unchecked.
* `#value-sanitization-algorithm`: the value a text-like control holds is the sanitized
  value; whether it is empty is judged after sanitization.
* JSON Schema (draft 2020-12, 10.3.2.3 `required`): a parameter listed as required must
  be present in the call. The advertised `required` list is the parameters on which
  `required` takes effect.

The input is a JSON object (RFC 8259 4): its member names are taken as distinct, the
later of two equal names winning, as `OrderedObject` reads it. A string is modelled as
its code points, `[]` being the empty string.
-/

namespace WebMCP

/-- A string as its code points; `[]` is the empty string. -/
abbrev Text := List Nat

/-! ### Bool and list helpers, each with its `Prop` meaning (no `propext`) -/

theorem band_left : ∀ {a b : Bool}, (a && b) = true → a = true
  | true, _, _ => rfl
  | false, _, h => h

theorem band_right : ∀ {a b : Bool}, (a && b) = true → b = true
  | true, _, h => h
  | false, _, h => Bool.noConfusion h

theorem band_intro : ∀ {a b : Bool}, a = true → b = true → (a && b) = true
  | true, true, _, _ => rfl

theorem bnot_true : ∀ {a : Bool}, (!a) = true → a = false
  | false, _ => rfl
  | true, h => Bool.noConfusion h

/-- Every element satisfies `p`. -/
def allOf {α : Type} (p : α → Bool) : List α → Bool
  | [] => true
  | a :: l => p a && allOf p l

theorem allOf_mem {α : Type} {p : α → Bool} :
    ∀ {l : List α}, allOf p l = true → ∀ x, x ∈ l → p x = true
  | [], _, _, hx => nomatch hx
  | _ :: _, h, x, hx => by
      cases hx with
      | head _ => exact band_left h
      | tail _ hm => exact allOf_mem (band_right h) x hm

theorem allOf_intro {α : Type} {p : α → Bool} :
    ∀ {l : List α}, (∀ x, x ∈ l → p x = true) → allOf p l = true
  | [], _ => rfl
  | a :: l, h => band_intro (h a (List.Mem.head l))
      (allOf_intro (fun x hx => h x (List.Mem.tail a hx)))

/-- Boolean membership. -/
def memB (a : Text) : List Text → Bool
  | [] => false
  | b :: l => if a = b then true else memB a l

theorem memB_iff (a : Text) : ∀ (l : List Text), memB a l = true ↔ a ∈ l
  | [] => ⟨fun h => Bool.noConfusion h, fun h => nomatch h⟩
  | b :: l => by
      rcases Decidable.em (a = b) with h | h
      · have hm : memB a (b :: l) = true := if_pos h
        exact ⟨fun _ => h ▸ List.Mem.head l, fun _ => hm⟩
      · have hm : memB a (b :: l) = memB a l := if_neg h
        rw [hm]
        constructor
        · exact fun h' => List.Mem.tail b ((memB_iff a l).mp h')
        · intro hmem
          cases hmem with
          | head _ => exact absurd rfl h
          | tail _ hm' => exact (memB_iff a l).mpr hm'

/-- Boolean duplicate-freedom. -/
def nodupB : List Text → Bool
  | [] => true
  | a :: l => !memB a l && nodupB l

theorem nodupB_nodup : ∀ {l : List Text}, nodupB l = true → l.Nodup
  | [], _ => List.Pairwise.nil
  | a :: l, h => by
      have ha : memB a l = false := bnot_true (band_left h)
      refine List.Pairwise.cons (fun x hx hax => ?_) (nodupB_nodup (band_right h))
      rw [← hax] at hx
      have : memB a l = true := (memB_iff a l).mpr hx
      rw [ha] at this
      exact Bool.noConfusion this

/-- `[]` tests. -/
def isEmpty {α : Type} : List α → Bool
  | [] => true
  | _ :: _ => false

theorem isEmpty_false {α : Type} : ∀ {l : List α}, isEmpty l = false → l ≠ []
  | [], h, _ => Bool.noConfusion h
  | _ :: _, _, h => nomatch h

/-- The number of elements of `l` that are members of `o`. -/
def hits (o : List Text) : List Text → Nat
  | [] => 0
  | a :: l => if memB a o = true then hits o l + 1 else hits o l

theorem hits_le (o : List Text) : ∀ (l : List Text), hits o l ≤ l.length
  | [] => Nat.le_refl 0
  | a :: l => by
      rcases Decidable.em (memB a o = true) with h | h
      · show (if memB a o = true then hits o l + 1 else hits o l) ≤ l.length + 1
        rw [if_pos h]; exact Nat.succ_le_succ (hits_le o l)
      · show (if memB a o = true then hits o l + 1 else hits o l) ≤ l.length + 1
        rw [if_neg h]; exact Nat.le_succ_of_le (hits_le o l)

/-- All of `l` is offered exactly when every element hits. -/
theorem hits_eq_length_iff (o : List Text) :
    ∀ (l : List Text), hits o l = l.length ↔ allOf (fun v => memB v o) l = true
  | [] => ⟨fun _ => rfl, fun _ => rfl⟩
  | a :: l => by
      rcases Decidable.em (memB a o = true) with h | h
      · have e : hits o (a :: l) = hits o l + 1 := if_pos h
        rw [e]
        constructor
        · intro he
          exact band_intro h ((hits_eq_length_iff o l).mp (Nat.succ.inj he))
        · intro ha
          exact congrArg Nat.succ ((hits_eq_length_iff o l).mpr (band_right ha))
      · have e : hits o (a :: l) = hits o l := if_neg h
        rw [e]
        constructor
        · intro he
          have hc : (a :: l).length ≤ l.length := he ▸ hits_le o l
          exact absurd hc (Nat.not_succ_le_self _)
        · intro ha
          exact absurd (band_left ha) h

/-- The number of distinct elements (the size of the set `HashSet` builds). -/
def distinctCount : List Text → Nat
  | [] => 0
  | a :: l => if memB a l = true then distinctCount l else distinctCount l + 1

theorem distinctCount_le : ∀ (l : List Text), distinctCount l ≤ l.length
  | [] => Nat.le_refl 0
  | a :: l => by
      rcases Decidable.em (memB a l = true) with h | h
      · show (if memB a l = true then distinctCount l else distinctCount l + 1) ≤ l.length + 1
        rw [if_pos h]; exact Nat.le_succ_of_le (distinctCount_le l)
      · show (if memB a l = true then distinctCount l else distinctCount l + 1) ≤ l.length + 1
        rw [if_neg h]; exact Nat.succ_le_succ (distinctCount_le l)

/-- No repeats exactly when the distinct count is the length. -/
theorem distinctCount_eq_length_iff :
    ∀ (l : List Text), distinctCount l = l.length ↔ nodupB l = true
  | [] => ⟨fun _ => rfl, fun _ => rfl⟩
  | a :: l => by
      rcases Decidable.em (memB a l = true) with h | h
      · have e : distinctCount (a :: l) = distinctCount l := if_pos h
        have en : nodupB (a :: l) = (!memB a l && nodupB l) := rfl
        rw [e, en, h]
        constructor
        · intro he
          have hc : (a :: l).length ≤ l.length := he ▸ distinctCount_le l
          exact absurd hc (Nat.not_succ_le_self _)
        · intro hf
          exact Bool.noConfusion hf
      · have e : distinctCount (a :: l) = distinctCount l + 1 := if_neg h
        have hf : memB a l = false := by
          cases hm : memB a l with
          | false => rfl
          | true => exact absurd hm h
        have en : nodupB (a :: l) = (!memB a l && nodupB l) := rfl
        rw [e, en, hf]
        constructor
        · intro he
          exact (distinctCount_eq_length_iff l).mp (Nat.succ.inj he)
        · intro hn
          exact congrArg Nat.succ ((distinctCount_eq_length_iff l).mpr hn)

/-! ### Controls and offered values -/

/-- The control kinds a parameter can be made of. `textLike` is every input whose value
    is text: text, search, url, tel, email, password, number, date, month, week, time
    and datetime-local. `unsupported` is file, submit, image, reset and button. -/
inductive ControlKind where
  | textLike | textarea | select | checkbox | radio | hidden | range | color | unsupported
  deriving DecidableEq

/-- The kernel encoding: 0 to 8 in declaration order; every code from 8 up is
    `unsupported`. -/
def ControlKind.code : ControlKind → Nat
  | .textLike => 0 | .textarea => 1 | .select => 2 | .checkbox => 3 | .radio => 4
  | .hidden => 5 | .range => 6 | .color => 7 | .unsupported => 8

def ControlKind.ofCode : Nat → ControlKind
  | 0 => .textLike | 1 => .textarea | 2 => .select | 3 => .checkbox | 4 => .radio
  | 5 => .hidden | 6 => .range | 7 => .color | _ => .unsupported

theorem ControlKind.ofCode_code : ∀ (k : ControlKind), ControlKind.ofCode k.code = k
  | .textLike | .textarea | .select | .checkbox | .radio | .hidden | .range | .color
  | .unsupported => rfl

/-- `required` takes effect on a parameter control of this kind (`#attr-input-required`,
    the per-type lists). A required file input, never a parameter, still counts at
    submission (`submitAllowed`). -/
def requiredApplies : ControlKind → Bool
  | .textLike | .textarea | .select | .checkbox | .radio => true
  | .hidden | .range | .color | .unsupported => false

/-- `readonly` takes effect on this kind (`#attr-input-readonly`). -/
def readonlyApplies : ControlKind → Bool
  | .textLike | .textarea => true
  | .select | .checkbox | .radio | .hidden | .range | .color | .unsupported => false

/-- A kind that can be a parameter. -/
def kindSupported : ControlKind → Bool
  | .textLike | .textarea | .select | .checkbox | .radio | .hidden | .range | .color => true
  | .unsupported => false

/-- One named form control. -/
structure Control where
  kind : ControlKind
  /-- Disabled by its own attribute or by a disabled `fieldset` ancestor
      (`#concept-fe-disabled`). -/
  disabled : Bool
  /-- Carries the `readonly` attribute. -/
  readonly : Bool
  /-- Carries the `required` attribute. -/
  required : Bool

/-- A control a tool may set: a supported kind, not disabled, and not readonly where
    readonly takes effect. -/
def eligible (c : Control) : Bool :=
  kindSupported c.kind && !c.disabled && !(c.readonly && readonlyApplies c.kind)

/-- `required` takes effect on this control. -/
def requiredOn (c : Control) : Bool := c.required && requiredApplies c.kind

/-- A parameter is required when `required` takes effect on one of its controls. -/
def groupRequired : List Control → Bool
  | [] => false
  | c :: cs => requiredOn c || groupRequired cs

/-- An `option` (or a checkable member) and whether it is disabled
    (`#concept-option-disabled`: its own attribute or a disabled `optgroup` parent). -/
structure Choice where
  value : Text
  disabled : Bool

/-- The values a control offers: those of its enabled choices, in order. -/
def offered : List Choice → List Text
  | [] => []
  | c :: cs => if c.disabled = true then offered cs else c.value :: offered cs

/-! ### Parameters, arguments and the plan decision -/

/-- The shape of one parameter. `text` carries the control's value acceptance (the
    values its type allows, `accepts_value`; out of this section's scope) and its value
    sanitization (`#value-sanitization-algorithm`; for `textarea`, newline
    normalization), which gives the value the control holds;
    `select` carries whether the select has an enabled placeholder label option;
    `checkboxes` carries the values of its members on which `required` takes effect. -/
inductive Shape where
  /-- A text-like input or `textarea`. -/
  | text (accepts : Text → Bool) (sanitize : Text → Text)
  /-- A lone checkbox: a boolean. -/
  | flag
  /-- A single `select`. -/
  | select (offered : List Text) (placeholder : Bool)
  /-- A radio group. -/
  | radio (offered : List Text)
  /-- A `select multiple`. -/
  | multiSelect (offered : List Text)
  /-- Two or more checkboxes sharing a name. -/
  | checkboxes (offered : List Text) (requiredValues : List Text)

/-- The kernel encoding of a shape. -/
def Shape.code : Shape → Nat
  | .text _ _ => 0 | .flag => 1 | .select _ _ => 2 | .radio _ => 3
  | .multiSelect _ => 4 | .checkboxes _ _ => 5

/-- One parameter of a tool. `required` is `groupRequired` of its controls. -/
structure Param where
  name : Text
  shape : Shape
  required : Bool

/-- One argument of a call. A JSON scalar is its submitted text together with its boolean
    coercion (theorems W1 to W5: `none` when it has none); a JSON array of scalars is its
    texts; anything else (null, an object, an array holding a non-scalar) is `other`. -/
inductive Arg where
  | scalar (text : Text) (asBool : Option Bool)
  | array (items : List Text)
  | other

/-- A scalar argument judged by `f`; an array or another value is not a scalar. -/
def onScalar (f : Text → Option Bool → Bool) (otherwise : Bool) : Arg → Bool
  | .scalar t b => f t b
  | .array _ => otherwise
  | .other => otherwise

/-- An array argument judged by `f`; a scalar or another value is not an array. -/
def onArray (f : List Text → Bool) (otherwise : Bool) : Arg → Bool
  | .scalar _ _ => otherwise
  | .array vs => f vs
  | .other => otherwise

/-- The scalar has a boolean coercion. -/
def coerces : Option Bool → Bool
  | some _ => true
  | none => false

/-- The scalar coerces to `true`. -/
def coercesTrue : Option Bool → Bool
  | some true => true
  | some false => false
  | none => false

/-- The argument is a value the parameter allows. A choice is allowed only when its
    control offers it; a multi-valued parameter only when no value repeats. -/
def argOk : Shape → Arg → Bool
  | .text accepts _ => onScalar (fun t _ => accepts t) false
  | .flag => onScalar (fun _ b => coerces b) false
  | .select o _ => onScalar (fun t _ => memB t o) false
  | .radio o => onScalar (fun t _ => memB t o) false
  | .multiSelect o => onArray (fun vs => nodupB vs && allOf (fun v => memB v o) vs) false
  | .checkboxes o _ => onArray (fun vs => nodupB vs && allOf (fun v => memB v o) vs) false

/-- The number of `required` members left unchecked. -/
def unmet (req vs : List Text) : Nat := req.length - hits vs req

/-- Whether the control, set to the argument, is suffering from being missing
    (`#suffering-from-being-missing`). A text control holds the sanitized value; a single
    select selects the first offered option with the chosen value, which is the
    placeholder label option exactly when there is an enabled one and the value is
    empty; a radio group checks the members with the chosen value. -/
def missing : Shape → Arg → Bool
  | .text _ sanitize => onScalar (fun t _ => isEmpty (sanitize t)) true
  | .flag => onScalar (fun _ b => !coercesTrue b) true
  | .select _ placeholder => onScalar (fun t _ => placeholder && isEmpty t) true
  | .radio o => onScalar (fun t _ => !memB t o) true
  | .multiSelect _ => onArray (fun vs => isEmpty vs) true
  | .checkboxes _ req => onArray (fun vs => !decide (unmet req vs = 0)) true

/-- Required-parameter rule: a required parameter is present and not missing. -/
def requiredMet (required present isMissing : Bool) : Bool :=
  !required || (present && !isMissing)

def lookupParam (k : Text) : List Param → Option Param
  | [] => none
  | p :: ps => if p.name = k then some p else lookupParam k ps

def lookupArg (k : Text) : List (Text × Arg) → Option Arg
  | [] => none
  | e :: es => if e.1 = k then some e.2 else lookupArg k es

/-- One supplied argument: it names a parameter and that parameter allows it. -/
def entryOk (params : List Param) (e : Text × Arg) : Bool :=
  match lookupParam e.1 params with
  | none => false
  | some p => argOk p.shape e.2

/-- One parameter's required rule against the call. -/
def requiredOk (input : List (Text × Arg)) (p : Param) : Bool :=
  match lookupArg p.name input with
  | none => requiredMet p.required false true
  | some a => requiredMet p.required true (missing p.shape a)

/-- A call is planned exactly when every argument is allowed by the parameter it names
    and every required parameter is present and not missing. -/
def planAccepts (params : List Param) (input : List (Text × Arg)) : Bool :=
  allOf (entryOk params) input && allOf (requiredOk input) params

/-! ### Kernel-shaped statements of the same rules

Each production decision is a loop-free kernel over the fields below; `MoliProofs.lean`
proves each kernel equal to its field function, and the theorems here equate the field
functions with the definitions above. The loops (over controls, options, arguments and
parameters) stay in Rust and feed the kernels these fields:

* `webmcp_control_eligible(kind: u8, disabled: bool, readonly: bool) -> bool` is
  `eligible` with `kind` decoded by `ControlKind.ofCode` (`schema.rs`
  `parameter_controls`; `disabled` includes a disabled `fieldset` ancestor).
* `webmcp_required_applies(kind: u8) -> bool` is `requiredApplies (ofCode kind)`
  (`input_schema`'s `required` list).
* `webmcp_entry_accept(known: bool, value_ok: bool) -> bool` is `entryFields`
  (`prepare_fill`, once per argument).
* `webmcp_choice_accept(multiple: bool, count: u64, distinct: u64, offered_hits: u64)
  -> bool` is `choiceFields`; `offered_hits` counts given values among the enabled
  choices (`prepare_fill`, select and checkable-group branches). It decides repeats
  through `webmcp_values_unique` (theorem W6).
* `webmcp_value_missing(shape: u8, empty: bool, checked: bool, placeholder: bool,
  unmet: u64) -> bool` is `missingFields` with `shape` the `Shape.code`.
* `webmcp_required_met(required: bool, present: bool, missing: bool) -> bool` is
  `requiredMet` (`prepare_call`, once per parameter).
* `webmcp_submit_allowed(no_validate: bool, missing_required: u64) -> bool` is
  `submitFields` (`execute.rs`, after the updates and their events). -/

/-- The choice rule over counts: `count` values were given, `distinct` of them distinct,
    `offeredHits` of them offered. A single choice is one offered value. -/
def choiceFields (multiple : Bool) (count distinct offeredHits : Nat) : Bool :=
  if multiple = true then decide (distinct = count) && decide (offeredHits = count)
  else decide (count = 1) && decide (offeredHits = 1)

/-- The missing rule over observations of the control after the call: `empty` (the text,
    the chosen select value or the multi-select list is empty), `checked` (the checkbox,
    or some radio of the group, is checked), `placeholder` (the select has an enabled
    placeholder label option) and `unmetCount` (required checkboxes left unchecked).
    Codes outside 0 to 5 are missing. -/
def missingFields (shape : Nat) (empty checked placeholder : Bool) (unmetCount : Nat) : Bool :=
  match shape with
  | 0 => empty
  | 1 => !checked
  | 2 => placeholder && empty
  | 3 => !checked
  | 4 => empty
  | 5 => !decide (unmetCount = 0)
  | _ => true

/-- The supplied-argument rule: a known parameter that allows the value. -/
def entryFields (known valueOk : Bool) : Bool := known && valueOk

theorem choice_single_fields (o : List Text) (t : Text) :
    memB t o = choiceFields false 1 1 (hits o [t]) := by
  rcases Decidable.em (memB t o = true) with h | h
  · have e : hits o [t] = 1 := if_pos h
    rw [e, h]; rfl
  · have e : hits o [t] = 0 := if_neg h
    have hf : memB t o = false := by
      cases hm : memB t o with
      | false => rfl
      | true => exact absurd hm h
    rw [e, hf]; rfl

theorem choice_multi_fields (o vs : List Text) :
    (nodupB vs && allOf (fun v => memB v o) vs) =
      choiceFields true vs.length (distinctCount vs) (hits o vs) := by
  show _ = (decide (distinctCount vs = vs.length) && decide (hits o vs = vs.length))
  cases hn : nodupB vs with
  | true =>
      rw [decide_eq_true ((distinctCount_eq_length_iff vs).mpr hn)]
      cases ha : allOf (fun v => memB v o) vs with
      | true => rw [decide_eq_true ((hits_eq_length_iff o vs).mpr ha)]
      | false =>
          rw [decide_eq_false (fun he => Bool.noConfusion
            (((hits_eq_length_iff o vs).mp he).symm.trans ha))]
  | false =>
      rw [decide_eq_false (fun he => Bool.noConfusion
        (((distinctCount_eq_length_iff vs).mp he).symm.trans hn))]
      rfl

/-- `argOk` on a choice shape is `choiceFields` of the counts production computes. -/
theorem argOk_choice_fields (s : Shape) (a : Arg) :
    (∀ o ph t b, s = .select o ph → a = .scalar t b →
      argOk s a = choiceFields false 1 1 (hits o [t])) ∧
    (∀ o t b, s = .radio o → a = .scalar t b →
      argOk s a = choiceFields false 1 1 (hits o [t])) ∧
    (∀ o vs, s = .multiSelect o → a = .array vs →
      argOk s a = choiceFields true vs.length (distinctCount vs) (hits o vs)) ∧
    (∀ o req vs, s = .checkboxes o req → a = .array vs →
      argOk s a = choiceFields true vs.length (distinctCount vs) (hits o vs)) := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro o ph t b hs ha; subst hs; subst ha; exact choice_single_fields o t
  · intro o t b hs ha; subst hs; subst ha; exact choice_single_fields o t
  · intro o vs hs ha; subst hs; subst ha; exact choice_multi_fields o vs
  · intro o req vs hs ha; subst hs; subst ha; exact choice_multi_fields o vs

/-- `missing` is `missingFields` of the observations production makes. -/
theorem missing_fields (s : Shape) (a : Arg) :
    (∀ acc san t b, s = .text acc san → a = .scalar t b →
      missing s a = missingFields 0 (isEmpty (san t)) false false 0) ∧
    (∀ t b, s = .flag → a = .scalar t b →
      missing s a = missingFields 1 false (coercesTrue b) false 0) ∧
    (∀ o ph t b, s = .select o ph → a = .scalar t b →
      missing s a = missingFields 2 (isEmpty t) false ph 0) ∧
    (∀ o t b, s = .radio o → a = .scalar t b →
      missing s a = missingFields 3 false (memB t o) false 0) ∧
    (∀ o vs, s = .multiSelect o → a = .array vs →
      missing s a = missingFields 4 (isEmpty vs) false false 0) ∧
    (∀ o req vs, s = .checkboxes o req → a = .array vs →
      missing s a = missingFields 5 false false false (unmet req vs)) := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro acc san t b hs ha; subst hs; subst ha; rfl
  · intro t b hs ha; subst hs; subst ha; rfl
  · intro o ph t b hs ha; subst hs; subst ha; rfl
  · intro o t b hs ha; subst hs; subst ha; rfl
  · intro o vs hs ha; subst hs; subst ha; rfl
  · intro o req vs hs ha; subst hs; subst ha; rfl

/-- `entryOk` is `entryFields` of whether the name is known and the value allowed. -/
theorem entry_fields (params : List Param) (k : Text) (a : Arg) :
    entryOk params (k, a) = match lookupParam k params with
      | none => entryFields false false
      | some p => entryFields true (argOk p.shape a) := by
  unfold entryOk
  cases lookupParam k params with
  | none => rfl
  | some p => show argOk p.shape a = (true && argOk p.shape a); rfl

/-! ### Lookup facts -/

theorem lookupParam_some {k : Text} {p : Param} :
    ∀ {ps : List Param}, lookupParam k ps = some p → p ∈ ps ∧ p.name = k
  | [], h => nomatch h
  | q :: qs, h => by
      rcases Decidable.em (q.name = k) with hq | hq
      · have e : lookupParam k (q :: qs) = some q := if_pos hq
        rw [e] at h
        rw [← Option.some.inj h]
        exact ⟨List.Mem.head qs, hq⟩
      · have e : lookupParam k (q :: qs) = lookupParam k qs := if_neg hq
        rw [e] at h
        have r := lookupParam_some h
        exact ⟨List.Mem.tail q r.1, r.2⟩

theorem lookupArg_mem {k : Text} {a : Arg} :
    ∀ {es : List (Text × Arg)}, lookupArg k es = some a → (k, a) ∈ es
  | [], h => nomatch h
  | e :: es, h => by
      rcases Decidable.em (e.1 = k) with he | he
      · have r : lookupArg k (e :: es) = some e.2 := if_pos he
        rw [r] at h
        have hk : e = (k, a) := by
          cases e with
          | mk x y => cases he; cases Option.some.inj h; rfl
        rw [← hk]
        exact List.Mem.head es
      · have r : lookupArg k (e :: es) = lookupArg k es := if_neg he
        rw [r] at h
        exact List.Mem.tail e (lookupArg_mem h)

/-! ### What is impossible -/

/-- An accepted call names only parameters the tool has, and each argument is allowed
    by the parameter it names. -/
theorem webmcp_accepted_names_known (params : List Param) (input : List (Text × Arg))
    (h : planAccepts params input = true) (k : Text) (a : Arg) (hin : (k, a) ∈ input) :
    ∃ p, lookupParam k params = some p ∧ p ∈ params ∧ p.name = k ∧
      argOk p.shape a = true := by
  have he := allOf_mem (band_left h) (k, a) hin
  unfold entryOk at he
  cases hl : lookupParam k params with
  | none => rw [hl] at he; exact Bool.noConfusion he
  | some p =>
      rw [hl] at he
      exact ⟨p, rfl, (lookupParam_some hl).1, (lookupParam_some hl).2, he⟩

/-- An argument naming no parameter is never accepted. -/
theorem webmcp_unknown_rejected (params : List Param) (input : List (Text × Arg))
    (k : Text) (a : Arg) (hin : (k, a) ∈ input) (hk : lookupParam k params = none) :
    planAccepts params input = false := by
  cases h : planAccepts params input with
  | false => rfl
  | true =>
      have ⟨p, hp, _⟩ := webmcp_accepted_names_known params input h k a hin
      rw [hk] at hp
      exact nomatch hp

/-- An accepted call never omits a required parameter, and never leaves one missing:
    the argument for it is present, allowed and not missing. -/
theorem webmcp_accepted_required_present (params : List Param) (input : List (Text × Arg))
    (h : planAccepts params input = true) (p : Param) (hp : p ∈ params)
    (hname : lookupParam p.name params = some p) (hreq : p.required = true) :
    ∃ a, lookupArg p.name input = some a ∧ argOk p.shape a = true ∧
      missing p.shape a = false := by
  have hr := allOf_mem (band_right h) p hp
  unfold requiredOk at hr
  cases hl : lookupArg p.name input with
  | none =>
      rw [hl] at hr
      have : (!p.required || (false && !true)) = true := hr
      rw [hreq] at this
      exact Bool.noConfusion this
  | some a =>
      rw [hl] at hr
      have hr' : (!p.required || (true && !missing p.shape a)) = true := hr
      rw [hreq] at hr'
      have hm : missing p.shape a = false := bnot_true hr'
      have ⟨q, hq, _, _, hok⟩ :=
        webmcp_accepted_names_known params input h p.name a (lookupArg_mem hl)
      rw [hname] at hq
      cases Option.some.inj hq
      exact ⟨a, rfl, hok, hm⟩

/-- A single select is set only to a value it offers. -/
theorem webmcp_select_offered (o : List Text) (ph : Bool) (a : Arg)
    (h : argOk (.select o ph) a = true) : ∃ t b, a = .scalar t b ∧ t ∈ o := by
  cases a with
  | scalar t b => exact ⟨t, b, rfl, (memB_iff t o).mp h⟩
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A radio group is set only to a value one of its members offers. -/
theorem webmcp_radio_offered (o : List Text) (a : Arg)
    (h : argOk (.radio o) a = true) : ∃ t b, a = .scalar t b ∧ t ∈ o := by
  cases a with
  | scalar t b => exact ⟨t, b, rfl, (memB_iff t o).mp h⟩
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A multiple select is set only to offered values, none repeated. -/
theorem webmcp_multiselect_offered_nodup (o : List Text) (a : Arg)
    (h : argOk (.multiSelect o) a = true) :
    ∃ vs, a = .array vs ∧ vs.Nodup ∧ ∀ v, v ∈ vs → v ∈ o := by
  cases a with
  | array vs =>
      exact ⟨vs, rfl, nodupB_nodup (band_left h),
        fun v hv => (memB_iff v o).mp (allOf_mem (band_right h) v hv)⟩
  | scalar _ _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A checkbox group is set only to offered values, none repeated. -/
theorem webmcp_checkboxes_offered_nodup (o req : List Text) (a : Arg)
    (h : argOk (.checkboxes o req) a = true) :
    ∃ vs, a = .array vs ∧ vs.Nodup ∧ ∀ v, v ∈ vs → v ∈ o := by
  cases a with
  | array vs =>
      exact ⟨vs, rfl, nodupB_nodup (band_left h),
        fun v hv => (memB_iff v o).mp (allOf_mem (band_right h) v hv)⟩
  | scalar _ _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A required lone checkbox is never left unchecked: only a value coercing to `true`
    satisfies it. -/
theorem webmcp_required_flag_checked (a : Arg) (h : missing .flag a = false) :
    ∃ t, a = .scalar t (some true) := by
  cases a with
  | scalar t b =>
      cases b with
      | none => exact Bool.noConfusion h
      | some v =>
          cases v with
          | true => exact ⟨t, rfl⟩
          | false => exact Bool.noConfusion h
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A required text control never holds an empty (sanitized) value. -/
theorem webmcp_required_text_nonempty (acc : Text → Bool) (san : Text → Text) (a : Arg)
    (h : missing (.text acc san) a = false) : ∃ t b, a = .scalar t b ∧ san t ≠ [] := by
  cases a with
  | scalar t b => exact ⟨t, b, rfl, isEmpty_false h⟩
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A required select with an enabled placeholder label option is never left on it. -/
theorem webmcp_required_select_not_placeholder (o : List Text) (a : Arg)
    (h : missing (.select o true) a = false) : ∃ t b, a = .scalar t b ∧ t ≠ [] := by
  cases a with
  | scalar t b => exact ⟨t, b, rfl, isEmpty_false h⟩
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A required radio group always ends with a checked member. -/
theorem webmcp_required_radio_checked (o : List Text) (a : Arg)
    (h : missing (.radio o) a = false) : ∃ t b, a = .scalar t b ∧ t ∈ o := by
  cases a with
  | scalar t b =>
      refine ⟨t, b, rfl, (memB_iff t o).mp ?_⟩
      cases hm : memB t o with
      | true => rfl
      | false =>
          have : missing (.radio o) (.scalar t b) = !memB t o := rfl
          rw [this, hm] at h
          exact Bool.noConfusion h
  | array _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- A required multiple select is never left with nothing selected. -/
theorem webmcp_required_multiselect_nonempty (o : List Text) (a : Arg)
    (h : missing (.multiSelect o) a = false) : ∃ vs, a = .array vs ∧ vs ≠ [] := by
  cases a with
  | array vs => exact ⟨vs, rfl, isEmpty_false h⟩
  | scalar _ _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

theorem unmet_zero_cover (vs : List Text) :
    ∀ (req : List Text), unmet req vs = 0 → ∀ r, r ∈ req → r ∈ vs := by
  intro req h r hr
  have hle : req.length ≤ hits vs req := by
    rcases Nat.le_total req.length (hits vs req) with c | c
    · exact c
    · have e := Arith.sub_add_cancel req.length (hits vs req) c
      have h' : req.length - hits vs req = 0 := h
      rw [h', Nat.zero_add] at e
      rw [e]; exact Nat.le_refl _
  have heq : hits vs req = req.length := Nat.le_antisymm (hits_le vs req) hle
  exact (memB_iff r vs).mp (allOf_mem ((hits_eq_length_iff vs req).mp heq) r hr)

/-- A checkbox group is never left with a required member unchecked. -/
theorem webmcp_required_checkboxes_cover (o req : List Text) (a : Arg)
    (h : missing (.checkboxes o req) a = false) :
    ∃ vs, a = .array vs ∧ ∀ r, r ∈ req → r ∈ vs := by
  cases a with
  | array vs =>
      refine ⟨vs, rfl, unmet_zero_cover vs req ?_⟩
      cases hu : unmet req vs with
      | zero => rfl
      | succ n =>
          have : missing (.checkboxes o req) (.array vs) = !decide (unmet req vs = 0) := rfl
          rw [this, hu] at h
          exact Bool.noConfusion h
  | scalar _ _ => exact Bool.noConfusion h
  | other => exact Bool.noConfusion h

/-- An offered value is the value of an enabled choice: a disabled option is never
    offered. -/
theorem webmcp_offered_enabled :
    ∀ (cs : List Choice) (v : Text), v ∈ offered cs →
      ∃ c, c ∈ cs ∧ c.value = v ∧ c.disabled = false
  | [], _, hv => nomatch hv
  | c :: cs, v, hv => by
      cases hd : c.disabled with
      | true =>
          have e : offered (c :: cs) = offered cs := if_pos hd
          rw [e] at hv
          have ⟨d, hd', hv', hdis⟩ := webmcp_offered_enabled cs v hv
          exact ⟨d, List.Mem.tail c hd', hv', hdis⟩
      | false =>
          have e : offered (c :: cs) = c.value :: offered cs :=
            if_neg (fun h => Bool.noConfusion (hd.symm.trans h))
          rw [e] at hv
          cases hv with
          | head _ => exact ⟨c, List.Mem.head cs, rfl, hd⟩
          | tail _ hm =>
              have ⟨d, hd', hv', hdis⟩ := webmcp_offered_enabled cs v hm
              exact ⟨d, List.Mem.tail c hd', hv', hdis⟩

/-- An eligible control is enabled, of a supported kind, and not readonly where
    readonly takes effect. -/
theorem webmcp_eligible_enabled (c : Control) (h : eligible c = true) :
    c.disabled = false ∧ kindSupported c.kind = true ∧
      (readonlyApplies c.kind = true → c.readonly = false) := by
  have h1 := band_left h
  have hro := bnot_true (band_right h)
  refine ⟨bnot_true (band_right h1), band_left h1, fun hr => ?_⟩
  cases hc : c.readonly with
  | false => rfl
  | true =>
      have : (c.readonly && readonlyApplies c.kind) = true := by rw [hc, hr]; rfl
      rw [this] at hro
      exact Bool.noConfusion hro

/-- `readonly` excludes no control it does not apply to: an enabled checkbox, radio,
    select, hidden, range or color control is eligible whatever its `readonly`. -/
theorem webmcp_readonly_inert (c : Control) (hd : c.disabled = false)
    (hk : readonlyApplies c.kind = false) (hs : kindSupported c.kind = true) :
    eligible c = true := by
  unfold eligible
  rw [hd, hk, hs]
  cases c.readonly <;> rfl

/-- `required` never takes effect on a hidden, range, color or unsupported control. -/
theorem webmcp_required_inapplicable (c : Control)
    (hk : c.kind = .hidden ∨ c.kind = .range ∨ c.kind = .color ∨ c.kind = .unsupported) :
    requiredOn c = false := by
  unfold requiredOn
  rcases hk with hk | hk | hk | hk <;> rw [hk] <;> cases c.required <;> rfl

/-- The rule at work on a search form: a term (required), a single select with an
    enabled placeholder offering `a` and `b`, a required lone checkbox, a checkbox group
    whose member `y` is required. The values are code points. -/
theorem webmcp_plan_examples :
    let params : List Param :=
      [⟨[113], .text (fun _ => true) id, true⟩,
       ⟨[115], .select [[97], [98]] true, true⟩,
       ⟨[99], .flag, true⟩,
       ⟨[103], .checkboxes [[120], [121]] [[121]], true⟩]
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [98] none),
         ([99], .scalar [116] (some true)), ([103], .array [[121], [120]])] = true ∧
    -- the required checkbox left unchecked
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [98] none),
         ([99], .scalar [102] (some false)), ([103], .array [[121]])] = false ∧
    -- the required member of the group left unchecked
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [98] none),
         ([99], .scalar [116] (some true)), ([103], .array [[120]])] = false ∧
    -- an unoffered choice
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [122] none),
         ([99], .scalar [116] (some true)), ([103], .array [[121]])] = false ∧
    -- a repeated value
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [97] none),
         ([99], .scalar [116] (some true)), ([103], .array [[121], [121]])] = false ∧
    -- an unknown parameter
    planAccepts params
        [([113], .scalar [107] none), ([115], .scalar [97] none),
         ([99], .scalar [116] (some true)), ([103], .array [[121]]),
         ([110], .scalar [] none)] = false ∧
    -- the required term omitted
    planAccepts params
        [([115], .scalar [97] none), ([99], .scalar [116] (some true)),
         ([103], .array [[121]])] = false := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### Submission

HTML `#concept-form-submit`: unless the form has `novalidate` (or the submitter
`formnovalidate`), a form is submitted only when interactive constraint validation
passes, which it does not while any control is suffering from being missing. The state
judged is the form's state at submission, after the call's updates and every author
`input`/`change` handler they fired, and every enabled control counts, whether or not
it is a tool parameter. -/

/-- The number of `true` entries. -/
def countTrue : List Bool → Nat
  | [] => 0
  | b :: bs => if b = true then countTrue bs + 1 else countTrue bs

/-- Submission is allowed when validation is off or no control is missing; `missing`
    lists, for each enabled control on which `required` takes effect, whether it is
    suffering from being missing at submission. -/
def submitAllowed (noValidate : Bool) (missingRequired : List Bool) : Bool :=
  noValidate || allOf (fun m => !m) missingRequired

/-- The same rule over the count production makes. -/
def submitFields (noValidate : Bool) (missingCount : Nat) : Bool :=
  noValidate || decide (missingCount = 0)

theorem countTrue_zero_iff :
    ∀ (ms : List Bool), countTrue ms = 0 ↔ allOf (fun m => !m) ms = true
  | [] => ⟨fun _ => rfl, fun _ => rfl⟩
  | b :: bs => by
      cases b with
      | true =>
          have e : countTrue (true :: bs) = countTrue bs + 1 := if_pos rfl
          rw [e]
          exact ⟨fun h => Nat.noConfusion h, fun h => Bool.noConfusion h⟩
      | false =>
          have e : countTrue (false :: bs) = countTrue bs :=
            if_neg (fun h => Bool.noConfusion h)
          rw [e]
          exact countTrue_zero_iff bs

theorem submit_fields (noValidate : Bool) (ms : List Bool) :
    submitAllowed noValidate ms = submitFields noValidate (countTrue ms) := by
  cases noValidate with
  | true => rfl
  | false =>
      show allOf (fun m => !m) ms = decide (countTrue ms = 0)
      cases h : allOf (fun m => !m) ms with
      | true => rw [decide_eq_true ((countTrue_zero_iff ms).mpr h)]
      | false =>
          rw [decide_eq_false (fun hz => Bool.noConfusion
            (((countTrue_zero_iff ms).mp hz).symm.trans h))]

/-- A form with a missing required control is never submitted while validation is on. -/
theorem webmcp_submit_blocked_by_missing (ms : List Bool) (h : true ∈ ms) :
    submitAllowed false ms = false := by
  cases hs : submitAllowed false ms with
  | false => rfl
  | true =>
      have hall : allOf (fun m => !m) ms = true := hs
      exact Bool.noConfusion (allOf_mem hall true h)

end WebMCP

/-! ## Chromium cookie decryption (G9)

`src/cookie_import/chrome.rs` reads a Chromium `Cookies` store and
`src/cookie_import/crypto.rs` opens its encrypted values. This section states, over octet
lists, which octets the import must return as a cookie value, and as theorems what it must
never do: accept a PKCS#7 pad of 0 or above 16, remove more than the padding, decrypt a
value whose tag no key provider writes, read the `value` column of an encrypted row, or
remove a host digest from a store older than version 24 (or anything but that digest).

Sources, each read as the rule it states:
* RFC 5652 6.3 (RFC 2315 10.3): with block size `k` the input "shall be padded at the
  trailing end with k-(lth mod k) octets all having value k-(lth mod k)". Every input is
  padded, so the decrypted CBC input is whole blocks ending in `p` octets of value `p`,
  `1 ≤ p ≤ k`; "the padding can be removed unambiguously since ... no padding string is a
  suffix of another". AES has `k = 16`.
* Chromium `components/os_crypt/async/common/encryptor.cc`, `Encryptor::DecryptData`: an
  encrypted value starts with the tag of the key provider that wrote it, the tag is
  removed and the rest is decrypted with that provider's key; data whose start matches no
  provider's tag is not decrypted (the call fails). The providers
  (`components/os_crypt/async/browser/`): `posix_key_provider.cc` tags `v10`, AES-128-CBC
  with PBKDF2-HMAC-SHA1("peanuts", "saltysalt", 1); `freedesktop_secret_key_provider.cc`
  tags `v11`, AES-128-CBC from the Secret Service password, one PBKDF2 round;
  `keychain_key_provider.mm` (macOS) tags `v10`, AES-128-CBC from the Keychain password,
  1003 rounds; `dpapi_key_provider.cc` (Windows) tags `v10`, AES-256-GCM; the Windows
  app-bound provider tags `v20`, AES-256-GCM. No provider writes `v11` under AES-256-GCM,
  `v20` under AES-128-CBC, or `v11` on macOS.
* `Encryptor::Key::Decrypt` (AES-128-CBC): decrypt with the fixed IV of sixteen spaces and
  remove the PKCS#7 padding; if that fails, retry with the key PBKDF2-HMAC-SHA1("",
  "saltysalt", 1) (crbug.com/40055416).
* Chromium `net/extras/sqlite/sqlite_persistent_cookie_store.cc`,
  `MakeCookiesFromSQLStatement`: a row whose `value` and `encrypted_value` are both
  non-empty is not loaded (`kValuesExistInBothEncryptedAndPlaintext`); an empty
  `encrypted_value` leaves the `value` column as the value; otherwise the decrypted
  plaintext must start with SHA-256(`host_key`), 32 octets (`kHashFailed` if not), and
  exactly that prefix is removed. "Version 24 adds a SHA256 hash of the domain value to
  front of the encrypted_value": `DoMigrateDatabaseSchema` re-encrypts every value of a
  version 23 store as hash ++ value. A store below version 24 has no hash.

Deliberate readings:
* Chromium migrates an old store before it loads it; the importer reads the store as it
  is, so the hash rule is gated on the stored `meta` `version`. A store whose `version` is
  missing or is not a non-negative integer has no known plaintext layout, so its
  encrypted values are refused rather than read under a guessed version. Its unencrypted
  values need no version.
* The `meta` `version` is read as a natural number below 2^64; a value that is missing,
  negative, not an integer or too large is "no known version".
* A failure refuses the value (Chromium skips the row; the importer reports an error).
  No rule turns a failure into some other value.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its field function here, and the theorems
below equate the field functions with the rules over octets. The loops (over the
plaintext's trailing octets, the digest comparison, SHA-256, AES) stay in Rust and feed
the kernels these fields:
* `cookie_layout(len: u64, b0: u8, b1: u8, b2: u8) -> u8` is `layoutFields` over the
  `encrypted_value` length and its first three octets, `0` past the end
  (`chrome.rs` `split_prefix`); `layout_fields` equates it with `layoutOf`.
* `cookie_route(value_empty: bool, layout: u8, material: u8) -> u8` is `routeFields`:
  `layout` a `Layout.code`, `material` a `Material.code` (no key 0, a raw AES-256-GCM key
  1, Linux CBC 2, macOS CBC 3), the result a `Route.code` (`import_chrome_cookies_with`
  and `CookieDecryptor::decrypt`).
* `cookie_pkcs7_body_len(len: u64, last: u8, run: u64) -> (bool, u64)` is `pkcs7Fields`,
  `(true, n)` for `some n` and `(false, 0)` for `none`, over the decrypted length, its
  last octet (`0` when empty) and the number of trailing octets equal to it
  (`crypto.rs` `chromium_cbc_decrypt`); `pkcs7Unpad_iff` equates it with RFC 5652 6.3.
* `cookie_digest_strip(version_known: bool, version: u64, len: u64, digest_match: bool)
  -> (bool, u64)` is `digestFields`, `(true, k)` for `some k` and `(false, 0)` for `none`,
  `digest_match` being whether the plaintext starts with SHA-256(`host_key`)
  (`chrome.rs` `strip_host_digest`); `host_value_fields` equates it with `hostValue`.
-/

namespace CookieImport

/-- Octets as naturals. -/
abbrev Bytes := List Nat

/-! ### List facts proved from the definitions (the core `List` lemmas carry `propext`) -/

theorem length_append : ∀ (a b : Bytes), (a ++ b).length = a.length + b.length
  | [], b => (Nat.zero_add b.length).symm
  | _ :: a, b => by
      show (a ++ b).length + 1 = a.length + 1 + b.length
      rw [length_append a b, Nat.add_right_comm]

theorem length_replicate (x : Nat) : ∀ (n : Nat), (List.replicate n x).length = n
  | 0 => rfl
  | n + 1 => congrArg Nat.succ (length_replicate x n)

theorem take_append : ∀ (a b : Bytes), (a ++ b).take a.length = a
  | [], _ => rfl
  | x :: a, b => by
      show x :: (a ++ b).take a.length = x :: a
      rw [take_append a b]

theorem drop_append : ∀ (a b : Bytes), (a ++ b).drop a.length = b
  | [], _ => rfl
  | _ :: a, b => drop_append a b

theorem add_right_cancel {a b : Nat} (c : Nat) (h : a + c = b + c) : a = b :=
  Nat.le_antisymm (Arith.le_of_add_le_add_right c (h ▸ Nat.le_refl _))
    (Arith.le_of_add_le_add_right c (h ▸ Nat.le_refl _))

/-- `[]` tests. -/
def isNil : Bytes → Bool
  | [] => true
  | _ :: _ => false

theorem isNil_false : ∀ {l : Bytes}, l ≠ [] → isNil l = false
  | [], h => absurd rfl h
  | _ :: _, _ => rfl

/-! ### PKCS#7 padding (RFC 5652 6.3), block size 16 -/

/-- `l` is `body` padded per RFC 5652 6.3 with block size 16: whole blocks (at least one),
    ending in a padding string of `p` octets of value `p` with `1 ≤ p ≤ 16`. -/
def Padded (l body : Bytes) : Prop :=
  0 < l.length ∧ l.length % 16 = 0 ∧
    ∃ p, 1 ≤ p ∧ p ≤ 16 ∧ l = body ++ List.replicate p p

/-- The last octet; `0` (never a valid pad) for no octets. -/
def lastOf : Bytes → Nat
  | [] => 0
  | [a] => a
  | _ :: b :: l => lastOf (b :: l)

/-- The number of trailing octets equal to `p`. -/
def trailRun (p : Nat) : Bytes → Nat
  | [] => 0
  | a :: l =>
      if trailRun p l = l.length then (if a = p then l.length + 1 else l.length)
      else trailRun p l

/-- The padding decision on what the Rust observes of the decrypted plaintext: its length
    `len`, its last octet `last` and the number `run` of trailing octets equal to `last`.
    The result is the length of the body that remains. -/
def pkcs7Fields (len last run : Nat) : Option Nat :=
  if 0 < len ∧ len % 16 = 0 ∧ 1 ≤ last ∧ last ≤ 16 ∧ last ≤ len ∧ last ≤ run then
    some (len - last)
  else none

/-- Padding removal: the body when `l` is padded, as decided on its observations. -/
def pkcs7Unpad (l : Bytes) : Option Bytes :=
  match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
  | some n => some (l.take n)
  | none => none

theorem lastOf_append : ∀ (b c : Bytes), c ≠ [] → lastOf (b ++ c) = lastOf c
  | [], _, _ => rfl
  | [_], [], h => absurd rfl h
  | [_], _ :: _, _ => rfl
  | _ :: b :: l, c, h => lastOf_append (b :: l) c h

theorem lastOf_replicate (p : Nat) : ∀ (n : Nat), lastOf (List.replicate (n + 1) p) = p
  | 0 => rfl
  | n + 1 => lastOf_replicate p n

theorem lastOf_padded {b : Bytes} {p : Nat} (hp : 1 ≤ p) :
    lastOf (b ++ List.replicate p p) = p := by
  cases p with
  | zero => exact absurd hp (by decide)
  | succ q =>
      rw [lastOf_append b (List.replicate (q + 1) (q + 1))
        (fun h => nomatch (show (q + 1) :: List.replicate q (q + 1) = [] from h))]
      exact lastOf_replicate (q + 1) q

theorem trailRun_le (p : Nat) : ∀ (l : Bytes), trailRun p l ≤ l.length
  | [] => Nat.le_refl 0
  | a :: l => by
      show (if trailRun p l = l.length then (if a = p then l.length + 1 else l.length)
        else trailRun p l) ≤ l.length + 1
      by_cases h : trailRun p l = l.length
      · rw [if_pos h]
        by_cases ha : a = p
        · rw [if_pos ha]; exact Nat.le_refl _
        · rw [if_neg ha]; exact Nat.le_succ _
      · rw [if_neg h]; exact Nat.le_succ_of_le (trailRun_le p l)

theorem trailRun_cons (p a : Nat) (l : Bytes) : trailRun p l ≤ trailRun p (a :: l) := by
  show trailRun p l ≤ (if trailRun p l = l.length then (if a = p then l.length + 1
    else l.length) else trailRun p l)
  by_cases h : trailRun p l = l.length
  · rw [if_pos h]
    by_cases ha : a = p
    · rw [if_pos ha, h]; exact Nat.le_succ _
    · rw [if_neg ha, h]; exact Nat.le_refl _
  · rw [if_neg h]; exact Nat.le_refl _

theorem trailRun_append (p : Nat) : ∀ (b c : Bytes), trailRun p c ≤ trailRun p (b ++ c)
  | [], _ => Nat.le_refl _
  | a :: b, c => Nat.le_trans (trailRun_append p b c) (trailRun_cons p a (b ++ c))

theorem trailRun_replicate (p : Nat) : ∀ (n : Nat), trailRun p (List.replicate n p) = n
  | 0 => rfl
  | n + 1 => by
      show (if trailRun p (List.replicate n p) = (List.replicate n p).length then
        (if p = p then (List.replicate n p).length + 1 else (List.replicate n p).length)
        else trailRun p (List.replicate n p)) = n + 1
      rw [if_pos ((trailRun_replicate p n).trans (length_replicate p n).symm), if_pos rfl,
        length_replicate]

/-- The last `k` octets are `p` whenever at least `k` trailing octets equal `p`. -/
theorem drop_trailRun (p : Nat) : ∀ (l : Bytes) (k : Nat), k ≤ trailRun p l →
    l.drop (l.length - k) = List.replicate k p
  | [], k, hk => by
      have h0 : k = 0 := Nat.eq_zero_of_le_zero hk
      subst h0; rfl
  | a :: l, k, hk => by
      have hrun : trailRun p (a :: l) = (if trailRun p l = l.length then
          (if a = p then l.length + 1 else l.length) else trailRun p l) := rfl
      by_cases hle : k ≤ l.length
      · have hk' : k ≤ trailRun p l := by
          by_cases h : trailRun p l = l.length
          · rw [h]; exact hle
          · rw [hrun, if_neg h] at hk; exact hk
        have e : (a :: l).length - k = l.length - k + 1 := Arith.succ_sub l.length k hle
        rw [e]
        exact drop_trailRun p l k hk'
      · have hlen : k = l.length + 1 :=
          Nat.le_antisymm (Nat.le_trans hk (trailRun_le p (a :: l)))
            (Nat.lt_of_not_le hle)
        have h : trailRun p l = l.length := by
          by_cases h : trailRun p l = l.length
          · exact h
          · rw [hrun, if_neg h] at hk
            exact absurd (Nat.le_trans hk (trailRun_le p l)) hle
        have ha : a = p := by
          by_cases ha : a = p
          · exact ha
          · rw [hrun, if_pos h, if_neg ha] at hk
            exact absurd hk hle
        have hl : l.drop (l.length - l.length) = List.replicate l.length p :=
          drop_trailRun p l l.length (h ▸ Nat.le_refl _)
        rw [Nat.sub_self] at hl
        subst hlen
        rw [ha]
        show List.drop ((l.length + 1) - (l.length + 1)) (p :: l) = p :: List.replicate l.length p
        rw [Nat.sub_self]
        exact congrArg (List.cons p) hl

/-- RFC 5652 6.3: "the padding can be removed unambiguously". -/
theorem pkcs7_unique {l b b' : Bytes} (h : Padded l b) (h' : Padded l b') : b = b' := by
  obtain ⟨_, _, p, hp1, _, hl⟩ := h
  obtain ⟨_, _, p', hp1', _, hl'⟩ := h'
  have hpp : p = p' := by
    have e1 : lastOf l = p := hl ▸ lastOf_padded hp1
    have e2 : lastOf l = p' := hl' ▸ lastOf_padded hp1'
    exact e1.symm.trans e2
  subst hpp
  have hlen : b.length = b'.length := by
    have e := congrArg List.length (hl.symm.trans hl')
    rw [length_append, length_append] at e
    exact add_right_cancel _ e
  have e := congrArg (List.take b.length) (hl.symm.trans hl')
  rw [take_append, hlen, take_append] at e
  exact e

/-- What `pkcs7Unpad` returns is the body of a padded plaintext. -/
theorem pkcs7Unpad_sound {l b : Bytes} (h : pkcs7Unpad l = some b) : Padded l b := by
  by_cases hc : 0 < l.length ∧ l.length % 16 = 0 ∧ 1 ≤ lastOf l ∧ lastOf l ≤ 16 ∧
      lastOf l ≤ l.length ∧ lastOf l ≤ trailRun (lastOf l) l
  · have e : pkcs7Unpad l = some (l.take (l.length - lastOf l)) := by
      show (match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
        | some n => some (l.take n) | none => none) = _
      unfold pkcs7Fields
      rw [if_pos hc]
    have hb : l.take (l.length - lastOf l) = b := Option.some.inj (e.symm.trans h)
    obtain ⟨hpos, hmod, h1, h16, _, hrun⟩ := hc
    have hd := drop_trailRun (lastOf l) l (lastOf l) hrun
    have hsplit := List.take_append_drop (l.length - lastOf l) l
    rw [hb, hd] at hsplit
    exact ⟨hpos, hmod, lastOf l, h1, h16, hsplit.symm⟩
  · have e : pkcs7Unpad l = none := by
      show (match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
        | some n => some (l.take n) | none => none) = _
      unfold pkcs7Fields
      rw [if_neg hc]
    exact nomatch (e.symm.trans h)

/-- Every padded plaintext is accepted, with its body. -/
theorem pkcs7Unpad_complete {l b : Bytes} (h : Padded l b) : pkcs7Unpad l = some b := by
  obtain ⟨hpos, hmod, p, hp1, hp16, hl⟩ := h
  have hlast : lastOf l = p := hl ▸ lastOf_padded hp1
  have hlen : l.length = b.length + p := by
    rw [hl, length_append, length_replicate]
  have hrun : p ≤ trailRun p l := by
    rw [hl]
    have := trailRun_append p b (List.replicate p p)
    rw [trailRun_replicate] at this
    exact this
  have hple : p ≤ l.length := by rw [hlen]; exact Nat.le_add_left p b.length
  show (match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
    | some n => some (l.take n) | none => none) = _
  rw [hlast]
  unfold pkcs7Fields
  rw [if_pos ⟨hpos, hmod, hp1, hp16, hple, hrun⟩]
  show some (l.take (l.length - p)) = some b
  rw [hlen, Arith.add_sub_cancel]
  have e : l.take b.length = b := by
    have := take_append b (List.replicate p p)
    rw [← hl] at this
    exact this
  rw [e]

/-- `pkcs7Unpad` is exactly RFC 5652 6.3 padding removal. -/
theorem pkcs7Unpad_iff (l b : Bytes) : pkcs7Unpad l = some b ↔ Padded l b :=
  ⟨pkcs7Unpad_sound, pkcs7Unpad_complete⟩

/-- The rules on concrete plaintexts: `cookie` padded with ten `0x0a`; a whole padding
    block; a final octet 0; a final octet 17; and a pad of 2 whose other pad octet is 3. -/
theorem pkcs7_examples :
    pkcs7Unpad ([99, 111, 111, 107, 105, 101] ++ List.replicate 10 10) =
        some [99, 111, 111, 107, 105, 101] ∧
      pkcs7Unpad (List.replicate 16 16) = some [] ∧
      pkcs7Unpad (List.replicate 16 0) = none ∧
      pkcs7Unpad (List.replicate 16 17) = none ∧
      pkcs7Unpad [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 3, 2] = none ∧
      pkcs7Unpad (List.replicate 15 1) = none :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### What is impossible: padding -/

/-- A pad octet of 0 is never accepted. -/
theorem pkcs7_fields_rejects_zero (len run : Nat) : pkcs7Fields len 0 run = none :=
  if_neg (fun h => absurd h.2.2.1 (by decide))

/-- A pad octet above 16 is never accepted. -/
theorem pkcs7_fields_rejects_over_16 (len last run : Nat) (h : 16 < last) :
    pkcs7Fields len last run = none :=
  if_neg (fun hc => absurd (Nat.lt_of_lt_of_le h hc.2.2.2.1) (Nat.lt_irrefl 16))

/-- A plaintext that is not whole blocks, or is empty, is never accepted. -/
theorem pkcs7_fields_rejects_partial_block (len last run : Nat) (h : len % 16 ≠ 0) :
    pkcs7Fields len last run = none :=
  if_neg (fun hc => h hc.2.1)

theorem pkcs7_fields_rejects_empty (last run : Nat) : pkcs7Fields 0 last run = none :=
  if_neg (fun hc => absurd hc.1 (Nat.lt_irrefl 0))

/-- A pad longer than the plaintext is never accepted. -/
theorem pkcs7_fields_rejects_long_pad (len last run : Nat) (h : len < last) :
    pkcs7Fields len last run = none :=
  if_neg (fun hc => absurd (Nat.lt_of_lt_of_le h hc.2.2.2.2.1) (Nat.lt_irrefl len))

/-- A padding string with an octet other than its length is never accepted. -/
theorem pkcs7_fields_rejects_short_run (len last run : Nat) (h : run < last) :
    pkcs7Fields len last run = none :=
  if_neg (fun hc => absurd (Nat.lt_of_lt_of_le h hc.2.2.2.2.2) (Nat.lt_irrefl run))

/-- What is removed is the pad, `1` to `16` octets, and never more than the plaintext. -/
theorem pkcs7_fields_strip (len last run n : Nat) (h : pkcs7Fields len last run = some n) :
    n + last = len ∧ 1 ≤ last ∧ last ≤ 16 := by
  by_cases hc : 0 < len ∧ len % 16 = 0 ∧ 1 ≤ last ∧ last ≤ 16 ∧ last ≤ len ∧ last ≤ run
  · have e : pkcs7Fields len last run = some (len - last) := if_pos hc
    have hn : len - last = n := Option.some.inj (e.symm.trans h)
    rw [← hn]
    exact ⟨Arith.sub_add_cancel len last hc.2.2.2.2.1, hc.2.2.1, hc.2.2.2.1⟩
  · have e : pkcs7Fields len last run = none := if_neg hc
    exact nomatch (e.symm.trans h)

/-- On octets: a final octet of 0 is never a valid pad. -/
theorem pkcs7_rejects_zero_pad (l : Bytes) (h : lastOf l = 0) : pkcs7Unpad l = none := by
  show (match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
    | some n => some (l.take n) | none => none) = _
  rw [h, pkcs7_fields_rejects_zero]

/-- On octets: a final octet above 16 is never a valid pad. -/
theorem pkcs7_rejects_pad_over_16 (l : Bytes) (h : 16 < lastOf l) : pkcs7Unpad l = none := by
  show (match pkcs7Fields l.length (lastOf l) (trailRun (lastOf l) l) with
    | some n => some (l.take n) | none => none) = _
  rw [pkcs7_fields_rejects_over_16 _ _ _ h]

/-- On octets: the body is the plaintext less 1 to 16 trailing octets, never less. -/
theorem pkcs7_strips_at_most_a_block {l b : Bytes} (h : pkcs7Unpad l = some b) :
    b.length < l.length ∧ l.length ≤ b.length + 16 := by
  obtain ⟨_, _, p, hp1, hp16, hl⟩ := pkcs7Unpad_sound h
  have hlen : l.length = b.length + p := by rw [hl, length_append, length_replicate]
  rw [hlen]
  exact ⟨Nat.lt_of_lt_of_le (Nat.lt_succ_self _) (Nat.add_le_add_left hp1 _),
    Nat.add_le_add_left hp16 _⟩

/-- CBC opening (`Encryptor::Key::Decrypt`): `underKey` and `underEmpty` are the raw
    AES-128-CBC decryptions (IV sixteen spaces) under the provider's key and under the
    empty-password key. The first that unpads is the plaintext. -/
def cbcOpen (underKey underEmpty : Bytes) : Option Bytes :=
  match pkcs7Unpad underKey with
  | some b => some b
  | none => pkcs7Unpad underEmpty

/-- A CBC plaintext is always the body of a padded decryption, the provider key's first. -/
theorem cbcOpen_padded (x y b : Bytes) (h : cbcOpen x y = some b) :
    Padded x b ∨ ((∀ c, ¬ Padded x c) ∧ Padded y b) := by
  cases hx : pkcs7Unpad x with
  | some c =>
      have e : cbcOpen x y = some c := by
        show (match pkcs7Unpad x with | some b => some b | none => pkcs7Unpad y) = _
        rw [hx]
      rw [Option.some.inj (e.symm.trans h)] at hx
      exact Or.inl (pkcs7Unpad_sound hx)
  | none =>
      have e : cbcOpen x y = pkcs7Unpad y := by
        show (match pkcs7Unpad x with | some b => some b | none => pkcs7Unpad y) = _
        rw [hx]
      refine Or.inr ⟨fun c hc => ?_, pkcs7Unpad_sound (e.symm.trans h)⟩
      exact nomatch (hx.symm.trans (pkcs7Unpad_complete hc))

/-! ### The version tag (`Encryptor::DecryptData`) -/

/-- What an `encrypted_value` column holds. -/
inductive Layout where
  /-- Empty: the row is not encrypted. -/
  | plain
  /-- Tag `v10`. -/
  | v10
  /-- Tag `v11`. -/
  | v11
  /-- Tag `v20`. -/
  | v20
  /-- Non-empty without a provider's tag. -/
  | unknown
  deriving DecidableEq

/-- The kernel encoding: 0 to 4 in declaration order; every code from 4 up is `unknown`. -/
def Layout.code : Layout → Nat
  | .plain => 0 | .v10 => 1 | .v11 => 2 | .v20 => 3 | .unknown => 4

def Layout.ofCode : Nat → Layout
  | 0 => .plain | 1 => .v10 | 2 => .v11 | 3 => .v20 | _ => .unknown

theorem Layout.ofCode_code : ∀ (l : Layout), Layout.ofCode l.code = l
  | .plain | .v10 | .v11 | .v20 | .unknown => rfl

/-- The tag of the three leading octets: ASCII `v` = 118, `0` = 48, `1` = 49, `2` = 50. -/
def tagLayout (a b c : Nat) : Layout :=
  if a = 118 ∧ b = 49 ∧ c = 48 then .v10
  else if a = 118 ∧ b = 49 ∧ c = 49 then .v11
  else if a = 118 ∧ b = 50 ∧ c = 48 then .v20
  else .unknown

/-- The layout of an `encrypted_value` column. -/
def layoutOf : Bytes → Layout
  | [] => .plain
  | [_] => .unknown
  | [_, _] => .unknown
  | a :: b :: c :: _ => tagLayout a b c

/-- The octet at an index, `0` past the end. -/
def octetAt : Nat → Bytes → Nat
  | _, [] => 0
  | 0, a :: _ => a
  | n + 1, _ :: l => octetAt n l

/-- Kernel form: `len` is the column length and `b0 b1 b2` its first three octets (`0`
    past the end). The result is a `Layout.code`. -/
def layoutFields (len b0 b1 b2 : Nat) : Nat :=
  if len = 0 then 0 else if len < 3 then 4 else (tagLayout b0 b1 b2).code

theorem layout_fields (e : Bytes) :
    (layoutOf e).code = layoutFields e.length (octetAt 0 e) (octetAt 1 e) (octetAt 2 e) := by
  match e with
  | [] => rfl
  | [_] => rfl
  | [_, _] => rfl
  | a :: b :: c :: t =>
      show (tagLayout a b c).code = (if t.length + 3 = 0 then 0 else if t.length + 3 < 3 then 4
        else (tagLayout a b c).code)
      rw [if_neg (fun h => Nat.noConfusion h),
        if_neg (Nat.not_lt_of_le (Nat.le_add_left 3 t.length))]

/-- Only the empty column is unencrypted. -/
theorem layout_plain_iff (e : Bytes) : layoutOf e = .plain ↔ e = [] := by
  constructor
  · intro h
    match e, h with
    | [], _ => rfl
    | a :: b :: c :: t, h =>
        have h' : tagLayout a b c = .plain := h
        unfold tagLayout at h'
        by_cases h1 : a = 118 ∧ b = 49 ∧ c = 48
        · rw [if_pos h1] at h'; cases h'
        · by_cases h2 : a = 118 ∧ b = 49 ∧ c = 49
          · rw [if_neg h1, if_pos h2] at h'; cases h'
          · by_cases h3 : a = 118 ∧ b = 50 ∧ c = 48
            · rw [if_neg h1, if_neg h2, if_pos h3] at h'; cases h'
            · rw [if_neg h1, if_neg h2, if_neg h3] at h'; cases h'
  · intro h; rw [h]; rfl

/-- Each tag is exactly its three octets, and the body is what follows them. -/
theorem layout_tags (t : Bytes) :
    layoutOf (118 :: 49 :: 48 :: t) = .v10 ∧ layoutOf (118 :: 49 :: 49 :: t) = .v11 ∧
      layoutOf (118 :: 50 :: 48 :: t) = .v20 :=
  ⟨rfl, rfl, rfl⟩

/-- A tagged layout is only ever read from a column that starts with its tag. -/
theorem layout_tagged (e : Bytes) :
    (layoutOf e = .v10 → ∃ t, e = 118 :: 49 :: 48 :: t) ∧
    (layoutOf e = .v11 → ∃ t, e = 118 :: 49 :: 49 :: t) ∧
    (layoutOf e = .v20 → ∃ t, e = 118 :: 50 :: 48 :: t) := by
  match e with
  | [] => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h)⟩
  | [_] => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h)⟩
  | [_, _] => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h)⟩
  | a :: b :: c :: t =>
      have e : layoutOf (a :: b :: c :: t) = tagLayout a b c := rfl
      rw [e]
      unfold tagLayout
      by_cases h1 : a = 118 ∧ b = 49 ∧ c = 48
      · rw [if_pos h1]
        obtain ⟨ha, hb, hc⟩ := h1
        subst ha; subst hb; subst hc
        exact ⟨fun _ => ⟨t, rfl⟩, (fun h => nomatch h), (fun h => nomatch h)⟩
      · rw [if_neg h1]
        by_cases h2 : a = 118 ∧ b = 49 ∧ c = 49
        · rw [if_pos h2]
          obtain ⟨ha, hb, hc⟩ := h2
          subst ha; subst hb; subst hc
          exact ⟨(fun h => nomatch h), fun _ => ⟨t, rfl⟩, (fun h => nomatch h)⟩
        · rw [if_neg h2]
          by_cases h3 : a = 118 ∧ b = 50 ∧ c = 48
          · rw [if_pos h3]
            obtain ⟨ha, hb, hc⟩ := h3
            subst ha; subst hb; subst hc
            exact ⟨(fun h => nomatch h), (fun h => nomatch h), fun _ => ⟨t, rfl⟩⟩
          · rw [if_neg h3]
            exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h)⟩

/-- A non-empty column shorter than a tag carries no tag. -/
theorem layout_short_unknown (e : Bytes) (h0 : e ≠ []) (h3 : e.length < 3) :
    layoutOf e = .unknown := by
  match e, h0, h3 with
  | [], h0, _ => exact absurd rfl h0
  | [_], _, _ => rfl
  | [_, _], _, _ => rfl
  | _ :: _ :: _ :: t, _, h3 =>
      exact absurd h3 (Nat.not_lt_of_le (Nat.le_add_left 3 t.length))

/-! ### The key route -/

/-- The key material in hand: none; a caller-supplied AES-256-GCM key (the Windows
    layouts); or the platform's AES-128-CBC keys on Linux or macOS. -/
inductive Material where
  | noKey | gcm | linux | mac
  deriving DecidableEq

/-- The kernel encoding: 1 `gcm`, 2 `linux`, 3 `mac`; every other code is `noKey`. -/
def Material.code : Material → Nat
  | .noKey => 0 | .gcm => 1 | .linux => 2 | .mac => 3

def Material.ofCode : Nat → Material
  | 1 => .gcm | 2 => .linux | 3 => .mac | _ => .noKey

theorem Material.ofCode_code : ∀ (m : Material), Material.ofCode m.code = m
  | .noKey | .gcm | .linux | .mac => rfl

/-- How a row's value is obtained. -/
inductive Route where
  /-- The `value` column, as stored. -/
  | valueColumn
  /-- AES-128-CBC, key PBKDF2-HMAC-SHA1("peanuts", "saltysalt", 1) (Linux `v10`). -/
  | cbcPeanuts
  /-- AES-128-CBC, key from the Secret Service password, one round (Linux `v11`). -/
  | cbcSecretService
  /-- AES-128-CBC, key from the Keychain password, 1003 rounds (macOS `v10`). -/
  | cbcKeychain
  /-- AES-256-GCM with the supplied key (Windows `v10`, `v20`). -/
  | gcm
  /-- Refused. -/
  | reject
  deriving DecidableEq

/-- The kernel encoding: 0 to 5 in declaration order. -/
def Route.code : Route → Nat
  | .valueColumn => 0 | .cbcPeanuts => 1 | .cbcSecretService => 2 | .cbcKeychain => 3
  | .gcm => 4 | .reject => 5

/-- The key that opens a tagged value: exactly the provider that writes that tag under
    that material. -/
def keyRoute (m : Material) (l : Layout) : Route :=
  match m with
  | .noKey => .reject
  | .gcm =>
      match l with
      | .v10 => .gcm | .v20 => .gcm | .plain => .reject | .v11 => .reject | .unknown => .reject
  | .linux =>
      match l with
      | .v10 => .cbcPeanuts | .v11 => .cbcSecretService
      | .plain => .reject | .v20 => .reject | .unknown => .reject
  | .mac =>
      match l with
      | .v10 => .cbcKeychain | .plain => .reject | .v11 => .reject | .v20 => .reject
      | .unknown => .reject

/-- The route of a row: `valueEmpty` is whether its `value` column is empty. -/
def route (valueEmpty : Bool) (m : Material) : Layout → Route
  | .plain => .valueColumn
  | .unknown => .reject
  | .v10 => if valueEmpty = true then keyRoute m .v10 else .reject
  | .v11 => if valueEmpty = true then keyRoute m .v11 else .reject
  | .v20 => if valueEmpty = true then keyRoute m .v20 else .reject

/-- Kernel form over the codes: a `Route.code`. -/
def routeFields (valueEmpty : Bool) (layout material : Nat) : Nat :=
  (route valueEmpty (Material.ofCode material) (Layout.ofCode layout)).code

/-! ### What is impossible: the route -/

/-- A value without a provider's tag is never decrypted nor returned. -/
theorem route_unknown_rejected (ve : Bool) (m : Material) : route ve m .unknown = .reject :=
  rfl

/-- The `value` column is read exactly for an unencrypted row: ciphertext is never
    returned as a value, and an encrypted row's `value` column is never read. -/
theorem route_value_column_iff (ve : Bool) (m : Material) (l : Layout) :
    route ve m l = .valueColumn ↔ l = .plain := by
  constructor
  · intro h
    cases l with
    | plain => rfl
    | unknown => exact nomatch h
    | v10 => cases ve <;> cases m <;> exact nomatch h
    | v11 => cases ve <;> cases m <;> exact nomatch h
    | v20 => cases ve <;> cases m <;> exact nomatch h
  · intro h; rw [h]; rfl

/-- A row with both columns non-empty is refused. -/
theorem route_both_columns_rejected (m : Material) (l : Layout) (h : l ≠ .plain) :
    route false m l = .reject := by
  cases l with
  | plain => exact absurd rfl h
  | unknown => rfl
  | v10 => rfl
  | v11 => rfl
  | v20 => rfl

/-- Without key material no encrypted value is opened. -/
theorem route_no_key_rejected (ve : Bool) (l : Layout) (h : l ≠ .plain) :
    route ve .noKey l = .reject := by
  cases l with
  | plain => exact absurd rfl h
  | unknown => rfl
  | v10 => cases ve <;> rfl
  | v11 => cases ve <;> rfl
  | v20 => cases ve <;> rfl

/-- Each key opens only the tag its provider writes, on its platform, in a row whose
    `value` column is empty. -/
theorem route_key_tags (ve : Bool) (m : Material) (l : Layout) :
    (route ve m l = .cbcPeanuts → m = .linux ∧ l = .v10 ∧ ve = true) ∧
    (route ve m l = .cbcSecretService → m = .linux ∧ l = .v11 ∧ ve = true) ∧
    (route ve m l = .cbcKeychain → m = .mac ∧ l = .v10 ∧ ve = true) ∧
    (route ve m l = .gcm → m = .gcm ∧ (l = .v10 ∨ l = .v20) ∧ ve = true) := by
  cases l with
  | plain => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
      (fun h => nomatch h)⟩
  | unknown => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
      (fun h => nomatch h)⟩
  | v10 =>
      cases ve with
      | false => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
          (fun h => nomatch h)⟩
      | true =>
          cases m with
          | noKey => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
          | gcm => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              fun _ => ⟨rfl, Or.inl rfl, rfl⟩⟩
          | linux => exact ⟨fun _ => ⟨rfl, rfl, rfl⟩, (fun h => nomatch h),
              (fun h => nomatch h), (fun h => nomatch h)⟩
          | mac => exact ⟨(fun h => nomatch h), (fun h => nomatch h), fun _ => ⟨rfl, rfl, rfl⟩,
              (fun h => nomatch h)⟩
  | v11 =>
      cases ve with
      | false => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
          (fun h => nomatch h)⟩
      | true =>
          cases m with
          | noKey => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
          | gcm => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
          | linux => exact ⟨(fun h => nomatch h), fun _ => ⟨rfl, rfl, rfl⟩,
              (fun h => nomatch h), (fun h => nomatch h)⟩
          | mac => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
  | v20 =>
      cases ve with
      | false => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
          (fun h => nomatch h)⟩
      | true =>
          cases m with
          | noKey => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
          | gcm => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              fun _ => ⟨rfl, Or.inr rfl, rfl⟩⟩
          | linux => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩
          | mac => exact ⟨(fun h => nomatch h), (fun h => nomatch h), (fun h => nomatch h),
              (fun h => nomatch h)⟩

/-- `v11` is never opened with AES-256-GCM, and `v20` never with AES-128-CBC. -/
theorem route_v11_never_gcm (ve : Bool) (m : Material) : route ve m .v11 ≠ .gcm :=
  fun h => absurd ((route_key_tags ve m .v11).2.2.2 h).2.1
    (fun h' => h'.elim (fun e => nomatch e) (fun e => nomatch e))

theorem route_v20_gcm_or_rejected (ve : Bool) (m : Material) :
    route ve m .v20 = .gcm ∨ route ve m .v20 = .reject := by
  cases ve with
  | false => exact Or.inr rfl
  | true => cases m with
    | noKey => exact Or.inr rfl
    | gcm => exact Or.inl rfl
    | linux => exact Or.inr rfl
    | mac => exact Or.inr rfl

/-! ### The host digest (store version 24) -/

/-- `some rest` when `l` is `d` followed by `rest`; `none` when `l` does not start with `d`. -/
def stripPrefix : Bytes → Bytes → Option Bytes
  | [], l => some l
  | _ :: _, [] => none
  | a :: d, b :: l => if a = b then stripPrefix d l else none

theorem stripPrefix_some : ∀ {d l r : Bytes}, stripPrefix d l = some r → l = d ++ r
  | [], _, _, h => Option.some.inj h
  | _ :: _, [], _, h => nomatch h
  | a :: d, b :: l, r, h => by
      by_cases hab : a = b
      · have e : stripPrefix (a :: d) (b :: l) = stripPrefix d l := if_pos hab
        rw [e] at h
        rw [stripPrefix_some h, hab]
        rfl
      · have e : stripPrefix (a :: d) (b :: l) = none := if_neg hab
        rw [e] at h
        exact nomatch h

theorem stripPrefix_append : ∀ (d r : Bytes), stripPrefix d (d ++ r) = some r
  | [], _ => rfl
  | a :: d, r => by
      show (if a = a then stripPrefix d (d ++ r) else none) = some r
      rw [if_pos rfl, stripPrefix_append d r]

/-- Whether `l` starts with `d` (Rust `starts_with`). -/
def startsWith (d l : Bytes) : Bool :=
  match stripPrefix d l with
  | some _ => true
  | none => false

/-- The value inside a decrypted plaintext. `version` is the store's `meta` `version`,
    `none` when missing or not a non-negative integer; `digest` is SHA-256(`host_key`). -/
def hostValue (version : Option Nat) (digest plain : Bytes) : Option Bytes :=
  match version with
  | none => none
  | some v => if v < 24 then some plain else stripPrefix digest plain

/-- Kernel form: `known` and `version` are the `meta` version as read, `len` the
    plaintext length and `digestMatch` whether it starts with the 32-octet digest. The
    result is the number of leading octets to remove. -/
def digestFields (known : Bool) (version len : Nat) (digestMatch : Bool) : Option Nat :=
  if known = true then
    if version < 24 then some 0
    else if 32 ≤ len ∧ digestMatch = true then some 32 else none
  else none

/-- `hostValue` is `digestFields` of the observations, the removal being `drop`. -/
theorem host_value_fields (version : Option Nat) (digest plain : Bytes)
    (hd : digest.length = 32) :
    hostValue version digest plain =
      match digestFields version.isSome (version.getD 0) plain.length
          (startsWith digest plain) with
      | some k => some (plain.drop k)
      | none => none := by
  cases version with
  | none => rfl
  | some v =>
      show (if v < 24 then some plain else stripPrefix digest plain) =
        match (if true = true then (if v < 24 then some 0 else
          if 32 ≤ plain.length ∧ startsWith digest plain = true then some 32 else none)
          else none) with
        | some k => some (plain.drop k)
        | none => none
      rw [if_pos rfl]
      by_cases hv : v < 24
      · rw [if_pos hv, if_pos hv]; rfl
      · rw [if_neg hv, if_neg hv]
        cases hs : stripPrefix digest plain with
        | some r =>
            have hl := stripPrefix_some hs
            have hm : startsWith digest plain = true := by
              show (match stripPrefix digest plain with | some _ => true | none => false) = true
              rw [hs]
            have hlen : 32 ≤ plain.length := by
              rw [hl, length_append, hd]; exact Nat.le_add_right 32 r.length
            rw [if_pos ⟨hlen, hm⟩]
            show some r = some (plain.drop 32)
            rw [hl, ← hd, drop_append]
        | none =>
            have hm : startsWith digest plain = false := by
              show (match stripPrefix digest plain with | some _ => true | none => false) = false
              rw [hs]
            rw [if_neg (fun h => Bool.noConfusion (h.2.symm.trans hm))]

/-! ### What is impossible: the host digest -/

/-- Below version 24 nothing is removed. -/
theorem host_value_below_24 (v : Nat) (digest plain : Bytes) (h : v < 24) :
    hostValue (some v) digest plain = some plain :=
  if_pos h

/-- With no known version no plaintext is read. -/
theorem host_value_unknown_version (digest plain : Bytes) :
    hostValue none digest plain = none := rfl

/-- From version 24 exactly the digest is removed: the plaintext is the digest followed by
    the value. -/
theorem host_value_exact (v : Nat) (digest plain r : Bytes) (h24 : 24 ≤ v)
    (h : hostValue (some v) digest plain = some r) : plain = digest ++ r := by
  have e : hostValue (some v) digest plain = stripPrefix digest plain :=
    if_neg (Nat.not_lt_of_le h24)
  exact stripPrefix_some (e.symm.trans h)

/-- From version 24 a plaintext that does not start with the digest is refused. -/
theorem host_value_mismatch (v : Nat) (digest plain : Bytes) (h24 : 24 ≤ v)
    (h : startsWith digest plain = false) : hostValue (some v) digest plain = none := by
  have e : hostValue (some v) digest plain = stripPrefix digest plain :=
    if_neg (Nat.not_lt_of_le h24)
  rw [e]
  cases hs : stripPrefix digest plain with
  | none => rfl
  | some _ =>
      have : startsWith digest plain = true := by
        show (match stripPrefix digest plain with | some _ => true | none => false) = true
        rw [hs]
      exact Bool.noConfusion (this.symm.trans h)

/-- The rules on concrete stores: version 23 keeps the plaintext; version 24 removes the
    digest; version 24 refuses a plaintext without it; an unknown version refuses. -/
theorem host_value_examples (d r : Bytes) :
    hostValue (some 23) d (d ++ r) = some (d ++ r) ∧
      hostValue (some 24) d (d ++ r) = some r ∧
      hostValue (some 24) [7] [8] = none ∧
      hostValue none d (d ++ r) = none :=
  ⟨host_value_below_24 23 d (d ++ r) (by decide),
    (show hostValue (some 24) d (d ++ r) = stripPrefix d (d ++ r) from
      if_neg (t := some (d ++ r)) (Nat.lt_irrefl 24)).trans (stripPrefix_append d r),
    rfl, rfl⟩

/-- The kernel form removes nothing below version 24, exactly 32 octets of a long enough
    matching plaintext from version 24, and nothing at all without a known version. -/
theorem digest_fields_cases (known : Bool) (v len : Nat) (m : Bool) (s : Nat)
    (h : digestFields known v len m = some s) :
    known = true ∧ ((v < 24 ∧ s = 0) ∨ (24 ≤ v ∧ s = 32 ∧ 32 ≤ len ∧ m = true)) := by
  cases known with
  | false => exact nomatch h
  | true =>
      refine ⟨rfl, ?_⟩
      have e : digestFields true v len m = (if v < 24 then some 0 else
          if 32 ≤ len ∧ m = true then some 32 else none) := if_pos rfl
      rw [e] at h
      by_cases hv : v < 24
      · rw [if_pos hv] at h
        exact Or.inl ⟨hv, (Option.some.inj h).symm⟩
      · rw [if_neg hv] at h
        by_cases hm : 32 ≤ len ∧ m = true
        · rw [if_pos hm] at h
          exact Or.inr ⟨Nat.le_of_not_lt hv, (Option.some.inj h).symm, hm.1, hm.2⟩
        · rw [if_neg hm] at h
          exact nomatch h

/-- The kernel form never removes more than the plaintext. -/
theorem digest_fields_bounded (known : Bool) (v len : Nat) (m : Bool) (s : Nat)
    (h : digestFields known v len m = some s) : s ≤ len := by
  obtain ⟨_, hc⟩ := digest_fields_cases known v len m s h
  cases hc with
  | inl h0 => rw [h0.2]; exact Nat.zero_le len
  | inr h32 => rw [h32.2.1]; exact h32.2.2.1

/-! ### One row -/

/-- The value an opened body yields: its host value, or `none` when opening failed. -/
def openedValue (version : Option Nat) (digest : Bytes)
    (opened : Route → Bytes → Option Bytes) (r : Route) (body : Bytes) : Option Bytes :=
  match opened r body with
  | some plain => hostValue version digest plain
  | none => none

/-- The value of one row. `value` and `enc` are its `value` and `encrypted_value` columns,
    `digest` is SHA-256(`host_key`), and `opened r body` is the plaintext of `body` under
    route `r` (`cbcOpen` of the raw decryptions for a CBC route, the AES-256-GCM open of a
    12-octet nonce, ciphertext and 16-octet tag for `gcm`), `none` when it fails. -/
def rowValue (version : Option Nat) (m : Material) (digest value enc : Bytes)
    (opened : Route → Bytes → Option Bytes) : Option Bytes :=
  match route (isNil value) m (layoutOf enc) with
  | .valueColumn => some value
  | .reject => none
  | .cbcPeanuts => openedValue version digest opened .cbcPeanuts (enc.drop 3)
  | .cbcSecretService => openedValue version digest opened .cbcSecretService (enc.drop 3)
  | .cbcKeychain => openedValue version digest opened .cbcKeychain (enc.drop 3)
  | .gcm => openedValue version digest opened .gcm (enc.drop 3)

/-- `rowValue` by its route. -/
theorem rowValue_route (version : Option Nat) (m : Material) (digest value enc : Bytes)
    (opened : Route → Bytes → Option Bytes) :
    rowValue version m digest value enc opened =
      match route (isNil value) m (layoutOf enc) with
      | .valueColumn => some value
      | .reject => none
      | .cbcPeanuts => openedValue version digest opened .cbcPeanuts (enc.drop 3)
      | .cbcSecretService => openedValue version digest opened .cbcSecretService (enc.drop 3)
      | .cbcKeychain => openedValue version digest opened .cbcKeychain (enc.drop 3)
      | .gcm => openedValue version digest opened .gcm (enc.drop 3) := rfl

/-- An encrypted row's value is the host value of its opened body (tag removed). -/
theorem row_encrypted (version : Option Nat) (m : Material) (digest value enc x : Bytes)
    (opened : Route → Bytes → Option Bytes) (he : enc ≠ [])
    (h : rowValue version m digest value enc opened = some x) :
    ∃ r plain, route (isNil value) m (layoutOf enc) = r ∧ r ≠ .reject ∧
      opened r (enc.drop 3) = some plain ∧ hostValue version digest plain = some x := by
  have hnv : route (isNil value) m (layoutOf enc) ≠ .valueColumn := fun hv =>
    he ((layout_plain_iff enc).mp ((route_value_column_iff _ _ _).mp hv))
  have opened_some : ∀ r, r ≠ .reject → openedValue version digest opened r (enc.drop 3) = some x →
      ∃ plain, opened r (enc.drop 3) = some plain ∧ hostValue version digest plain = some x := by
    intro r _ ho
    cases hp : opened r (enc.drop 3) with
    | none =>
        have e : openedValue version digest opened r (enc.drop 3) = none := by
          show (match opened r (enc.drop 3) with
            | some plain => hostValue version digest plain | none => none) = none
          rw [hp]
        exact nomatch (e.symm.trans ho)
    | some plain =>
        have e : openedValue version digest opened r (enc.drop 3) =
            hostValue version digest plain := by
          show (match opened r (enc.drop 3) with
            | some plain => hostValue version digest plain | none => none) = _
          rw [hp]
        exact ⟨plain, rfl, e.symm.trans ho⟩
  rw [rowValue_route] at h
  cases hr : route (isNil value) m (layoutOf enc) with
  | valueColumn => exact absurd hr hnv
  | reject => rw [hr] at h; exact nomatch h
  | cbcPeanuts =>
      rw [hr] at h
      obtain ⟨plain, ho, hx⟩ := opened_some .cbcPeanuts (fun e => Route.noConfusion e) h
      exact ⟨_, plain, rfl, fun e => Route.noConfusion e, ho, hx⟩
  | cbcSecretService =>
      rw [hr] at h
      obtain ⟨plain, ho, hx⟩ := opened_some .cbcSecretService (fun e => Route.noConfusion e) h
      exact ⟨_, plain, rfl, fun e => Route.noConfusion e, ho, hx⟩
  | cbcKeychain =>
      rw [hr] at h
      obtain ⟨plain, ho, hx⟩ := opened_some .cbcKeychain (fun e => Route.noConfusion e) h
      exact ⟨_, plain, rfl, fun e => Route.noConfusion e, ho, hx⟩
  | gcm =>
      rw [hr] at h
      obtain ⟨plain, ho, hx⟩ := opened_some .gcm (fun e => Route.noConfusion e) h
      exact ⟨_, plain, rfl, fun e => Route.noConfusion e, ho, hx⟩

/-! ### What is impossible: one row -/

/-- An unencrypted row is its `value` column, untouched, whatever the version. -/
theorem row_plain (version : Option Nat) (m : Material) (digest value : Bytes)
    (opened : Route → Bytes → Option Bytes) :
    rowValue version m digest value [] opened = some value := rfl

/-- A row with both columns non-empty is refused. -/
theorem row_both_columns_rejected (version : Option Nat) (m : Material)
    (digest value enc : Bytes) (opened : Route → Bytes → Option Bytes)
    (hv : value ≠ []) (he : enc ≠ []) :
    rowValue version m digest value enc opened = none := by
  cases h : rowValue version m digest value enc opened with
  | none => rfl
  | some x =>
      obtain ⟨r, _, hr, hj, _, _⟩ := row_encrypted version m digest value enc x opened he h
      rw [isNil_false hv,
        route_both_columns_rejected m _ (fun e => he ((layout_plain_iff enc).mp e))] at hr
      exact absurd hr.symm hj

/-- An encrypted row of a store with no known version is refused. -/
theorem row_unknown_version_rejected (m : Material) (digest value enc : Bytes)
    (opened : Route → Bytes → Option Bytes) (he : enc ≠ []) :
    rowValue none m digest value enc opened = none := by
  cases h : rowValue none m digest value enc opened with
  | none => rfl
  | some x =>
      obtain ⟨_, _, _, _, _, hx⟩ := row_encrypted none m digest value enc x opened he h
      exact nomatch hx

/-- Below version 24 an encrypted row's value is its opened plaintext, nothing removed. -/
theorem row_below_24_untouched (v : Nat) (m : Material) (digest value enc x : Bytes)
    (opened : Route → Bytes → Option Bytes) (he : enc ≠ []) (h24 : v < 24)
    (h : rowValue (some v) m digest value enc opened = some x) :
    opened (route (isNil value) m (layoutOf enc)) (enc.drop 3) = some x := by
  obtain ⟨r, plain, hr, _, ho, hx⟩ := row_encrypted (some v) m digest value enc x opened he h
  rw [host_value_below_24 v digest plain h24] at hx
  rw [hr, ho, hx]

/-- From version 24 an encrypted row's plaintext is the digest followed by the value. -/
theorem row_from_24_strips_digest (v : Nat) (m : Material) (digest value enc x : Bytes)
    (opened : Route → Bytes → Option Bytes) (he : enc ≠ []) (h24 : 24 ≤ v)
    (h : rowValue (some v) m digest value enc opened = some x) :
    opened (route (isNil value) m (layoutOf enc)) (enc.drop 3) = some (digest ++ x) := by
  obtain ⟨r, plain, hr, _, ho, hx⟩ := row_encrypted (some v) m digest value enc x opened he h
  rw [hr, ho, host_value_exact v digest plain x h24 hx]

end CookieImport

/-! ## PDF output: `Page.printToPDF` page ranges and paper geometry (G4)

`src/cdp/dispatch.rs` (`page_print_to_pdf`, `PrintOptions`, `parse_page_ranges`) reads the
`Page.printToPDF` parameters and `src/pdf_out.rs` (`build_pdf`) writes the pages. This
section states which pages are printed and on what sheet, and as theorems what must never
happen: a printed page outside `1..=pageCount`, a page printed twice or out of document
order, a page that no range names, a request that names no page of the document answered
with some other page, margins that meet or exceed the sheet, or a scale outside
`[0.1, 2]`.

Sources, each read as the rule it states:
* CDP `Page.printToPDF`, `pageRanges`: "Paper ranges to print, one based, e.g., '1-5, 8,
  11-13'. Pages are printed in the document order, not in the order specified, and no more
  than once. Defaults to empty string, which implies the entire document is printed. The
  page numbers are quietly capped to actual page count of the document, and ranges beyond
  the end of the document are ignored. If this results in no pages to print, an error is
  reported. It is an error to specify a range with start greater than end."
* Chromium `components/printing/browser/print_to_pdf/pdf_print_utils.cc`,
  `TextPageRangesToPageRanges`: items are split on `,` (whitespace trimmed, empty items
  skipped); `N` is `N-N`, `-M` is `1-M`, `N-` is `N` to `kMaxPage` (`UINT32_MAX`) and `-`
  is every page; numbers are `uint32`; `from < 1 || from > to` is
  `kPageRangeSyntaxError`. A request whose ranges select no page of the document fails
  with `kPageCountExceeded` ("Page range exceeds page count").
* CDP `paperWidth` / `paperHeight`: "Paper width/height in inches. Defaults to 8.5 / 11
  inches." `marginTop` (and the other three): "Top margin in inches. Defaults to 1cm (~0.4
  inches)." `landscape`: "Paper orientation. Defaults to false." `scale`: "Scale of the
  webpage rendering. Defaults to 1."
* Chromium `GetPrintPagesParams` (same file): a paper side that is zero or negative, a
  negative margin, a scale outside `[0.1, 2]` ("scale is outside [0.1 - 2] range") and
  margins that leave an empty content area ("content area is empty") are invalid
  parameters; paper inches become points at `kPointsPerInch = 72`; `landscape` turns the
  sheet, so the width and height swap while each margin keeps its edge.
* ISO 32000-1 8.3.2.3: default user space has 72 units per inch (the `MediaBox` unit).
* JSON-RPC 2.0 5.1: -32602 is "Invalid params".

Deliberate readings:
* An out-of-document page is never moved onto a page of the document: a range is cut at
  the last page (CDP's "quietly capped"), a range wholly past it contributes nothing, and a
  request that leaves nothing to print is refused with -32602. Clamping a page number onto
  the last page (printing page 3 for "7" in a 3-page document) is exactly what is ruled
  out.
* Both refusals (a malformed range, and nothing left to print) are -32602 Invalid params.
* Lengths are judged in micro-inches (µin) and scale in millionths, each the CDP number
  rounded to the nearest unit; a negative or non-finite number, or one whose micro-point
  value does not fit in 64 bits, is refused before these rules run. Points are kept as
  micro-points (µpt): one inch is 72 points, so one µin is exactly 72 µpt. The default
  margin, 1 cm = 1/2.54 in, is `393701` µin (`default_margin_is_one_cm`).
* The content-area check is made on the sheet as printed (after `landscape`), and it is
  strict: margins whose sum equals the side leave an empty content area.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its field function here. The loops (over the
ranges, over the pages `1..=pageCount`) stay in Rust and are exactly the recursions
`rangesOk`, `selectFold` and `pickFrom` below:
* `pdf_range_ok(first: u32, last: u32) -> bool` is `rangeOk`.
* `pdf_range_step(acc: bool, first: u32, last: u32, page: u32) -> bool` is `selectStep`;
  `acc` starts as "no ranges were given" (`pageSelected`).
* `pdf_select_outcome(ranges_ok: bool, selected: u32) -> u8` is `outcomeFields` (0 print,
  1 syntax error, 2 page count exceeded); `selectPages_fields` equates the composition with
  `selectPages`.
* `pdf_scale_ok(scale: u64) -> bool` is `scaleOk` (millionths).
* `pdf_orient(landscape: bool, width: u64, height: u64) -> (u64, u64)` is `orient`.
* `pdf_content_extent(side: u64, a: u64, b: u64) -> (bool, u64)` is `contentFields`.
* `pdf_points(micro_in: u64) -> (bool, u64)` is `pointsFields`.
  `sheet_fields` equates the composition `sheetFromFields` with `sheetOf`.

The CSS layout box (96 px per inch, divided by the scale) and the cut into pages are float
layout outside these kernels; they are computed from the accepted `Sheet`, so the page
count they produce is the `pageCount` the selection is judged against.
-/

namespace PrintPdf

/-! ### Bool and list facts (no `propext`) -/

theorem and_true_iff : ∀ (a b : Bool), (a && b) = true ↔ a = true ∧ b = true
  | true, _ => ⟨fun h => ⟨rfl, h⟩, fun h => h.2⟩
  | false, _ => ⟨fun h => Bool.noConfusion h, fun h => Bool.noConfusion h.1⟩

theorem or_true_iff : ∀ (a b : Bool), (a || b) = true ↔ a = true ∨ b = true
  | true, _ => ⟨fun _ => Or.inl rfl, fun _ => rfl⟩
  | false, _ => ⟨Or.inr, fun h => h.elim (fun h => Bool.noConfusion h) id⟩

theorem and_comm' : ∀ (a b : Bool), (a && b) = (b && a)
  | true, true => rfl
  | true, false => rfl
  | false, true => rfl
  | false, false => rfl

theorem bool_eq_of_iff : ∀ {a b : Bool}, (a = true ↔ b = true) → a = b
  | true, true, _ => rfl
  | false, false, _ => rfl
  | true, false, h => Bool.noConfusion (h.mp rfl)
  | false, true, h => Bool.noConfusion (h.mpr rfl)

theorem isEmpty_true_iff {α : Type} : ∀ (l : List α), l.isEmpty = true ↔ l = []
  | [] => ⟨fun _ => rfl, fun _ => rfl⟩
  | _ :: _ => ⟨fun h => Bool.noConfusion h, fun h => nomatch h⟩

theorem mem_append_iff {α : Type} (x : α) : ∀ (a b : List α), x ∈ a ++ b ↔ x ∈ a ∨ x ∈ b
  | [], _ => ⟨Or.inr, fun h => h.elim (fun h => nomatch h) id⟩
  | y :: a, b =>
      ⟨fun h => by
        have h' : x ∈ y :: (a ++ b) := h
        cases h' with
        | head _ => exact Or.inl (List.Mem.head a)
        | tail _ hm =>
            cases (mem_append_iff x a b).mp hm with
            | inl ha => exact Or.inl (List.Mem.tail y ha)
            | inr hb => exact Or.inr hb,
      fun h => by
        show x ∈ y :: (a ++ b)
        cases h with
        | inl ha =>
            cases ha with
            | head _ => exact List.Mem.head _
            | tail _ hm => exact List.Mem.tail y ((mem_append_iff x a b).mpr (Or.inl hm))
        | inr hb => exact List.Mem.tail y ((mem_append_iff x a b).mpr (Or.inr hb))⟩

theorem mem_append_comm {α : Type} {x : α} {a b : List α} (h : x ∈ a ++ b) : x ∈ b ++ a :=
  (mem_append_iff x b a).mpr ((mem_append_iff x a b).mp h).symm

theorem append_nil_comm {α : Type} : ∀ (a b : List α), a ++ b = [] → b ++ a = []
  | [], [], _ => rfl
  | [], _ :: _, h => nomatch h
  | _ :: _, _, h => nomatch h

theorem eq_nil_of_no_mem {α : Type} : ∀ (l : List α), (∀ x, x ∈ l → False) → l = []
  | [], _ => rfl
  | a :: l, h => (h a (List.Mem.head l)).elim


/-! ### Page ranges -/

/-- A parsed `pageRanges` item, 1-based and inclusive: `N` is `⟨N, N⟩`, `N-M` is `⟨N, M⟩`,
    `-M` is `⟨1, M⟩`, `N-` is `⟨N, maxPage⟩` and `-` is `⟨1, maxPage⟩`. A number that is not
    a `uint32`, or an item that is none of these shapes, is a syntax error before any range
    exists. -/
structure PageRange where
  first : Nat
  last : Nat

/-- Chromium's `PageRange::kMaxPage`, `UINT32_MAX`: an open end. -/
def maxPage : Nat := 4294967295

/-- A range is well formed when it starts at page 1 or later and does not end before it
    starts (`range.from < 1 || range.from > range.to` is the syntax error). -/
def rangeOk (first last : Nat) : Bool :=
  decide (1 ≤ first) && decide (first ≤ last)

/-- Every range is well formed. -/
def rangesOk : List PageRange → Bool
  | [] => true
  | r :: rs => rangeOk r.first r.last && rangesOk rs

/-- One range's step in deciding whether `page` is printed: once named, a page stays named. -/
def selectStep (acc : Bool) (first last page : Nat) : Bool :=
  acc || (decide (first ≤ page) && decide (page ≤ last))

/-- The fold of `selectStep` over the ranges, in request order. -/
def selectFold (acc : Bool) (page : Nat) : List PageRange → Bool
  | [] => acc
  | r :: rs => selectFold (selectStep acc r.first r.last page) page rs

/-- `page` is printed: every page when no range is given, else when some range names it. -/
def pageSelected (rs : List PageRange) (page : Nat) : Bool :=
  selectFold rs.isEmpty page rs

/-- The printed pages among `p, p + 1, ..., p + n - 1`, in document order. -/
def pickFrom (rs : List PageRange) : Nat → Nat → List Nat
  | _, 0 => []
  | p, n + 1 =>
      if pageSelected rs p = true then p :: pickFrom rs (p + 1) n else pickFrom rs (p + 1) n

/-- What `Page.printToPDF` does with the page ranges of a `pageCount`-page document. -/
inductive Selection where
  /-- Print these pages (1-based), in this order. -/
  | pages (l : List Nat)
  /-- A range starts at 0 or ends before it starts (`kPageRangeSyntaxError`). -/
  | syntaxError
  /-- No page of the document is named (`kPageCountExceeded`). -/
  | exceedsPageCount

/-- The page selection: a malformed range is refused, then the named pages of the
    document are printed in document order, once each; if none is left, the request is
    refused. -/
def selectPages (rs : List PageRange) (pageCount : Nat) : Selection :=
  if rangesOk rs = true then
    match pickFrom rs 1 pageCount with
    | [] => .exceedsPageCount
    | p :: l => .pages (p :: l)
  else .syntaxError

/-- JSON-RPC 2.0 "Invalid params". -/
def invalidParams : Int := -32602

/-- The CDP error a selection answers with, if any. -/
def Selection.refusal : Selection → Option Int
  | .pages _ => none
  | .syntaxError => some invalidParams
  | .exceedsPageCount => some invalidParams

/-- The outcome on what the Rust observes after its loops: whether every range is well
    formed and how many pages were picked. `0` print, `1` syntax error, `2` page count
    exceeded. -/
def outcomeFields (ok : Bool) (selected : Nat) : Nat :=
  match ok with
  | false => 1
  | true => if selected = 0 then 2 else 0

/-- The selection an outcome code stands for, with the picked pages. -/
def decodeSelection : Nat → List Nat → Selection
  | 0, l => .pages l
  | 1, _ => .syntaxError
  | _, _ => .exceedsPageCount

/-! ### Page ranges: what the definitions mean -/

theorem rangeOk_iff (first last : Nat) :
    rangeOk first last = true ↔ 1 ≤ first ∧ first ≤ last :=
  (and_true_iff _ _).trans
    ⟨fun h => ⟨of_decide_eq_true h.1, of_decide_eq_true h.2⟩,
      fun h => ⟨decide_eq_true h.1, decide_eq_true h.2⟩⟩

theorem rangesOk_iff : ∀ (rs : List PageRange),
    rangesOk rs = true ↔ ∀ r, r ∈ rs → 1 ≤ r.first ∧ r.first ≤ r.last
  | [] => ⟨fun _ _ h => (nomatch h), fun _ => rfl⟩
  | r :: rs =>
      ⟨fun h x hx => by
        have h' := (and_true_iff (rangeOk r.first r.last) (rangesOk rs)).mp h
        cases hx with
        | head _ => exact (rangeOk_iff _ _).mp h'.1
        | tail _ hm => exact (rangesOk_iff rs).mp h'.2 x hm,
      fun h => (and_true_iff (rangeOk r.first r.last) (rangesOk rs)).mpr
        ⟨(rangeOk_iff _ _).mpr (h r (List.Mem.head rs)),
          (rangesOk_iff rs).mpr (fun x hx => h x (List.Mem.tail r hx))⟩⟩

theorem rangeOk_false {first last : Nat} (h : rangeOk first last = false) :
    first = 0 ∨ last < first := by
  cases first with
  | zero => exact Or.inl rfl
  | succ f =>
      refine Or.inr (Nat.lt_of_not_le (fun hle => ?_))
      have ht : rangeOk (f + 1) last = true :=
        (rangeOk_iff _ _).mpr ⟨Nat.succ_le_succ (Nat.zero_le f), hle⟩
      exact Bool.noConfusion (h.symm.trans ht)

theorem rangesOk_false : ∀ (rs : List PageRange), rangesOk rs = false →
    ∃ r, r ∈ rs ∧ (r.first = 0 ∨ r.last < r.first)
  | [], h => Bool.noConfusion h
  | r :: rs, h => by
      cases hr : rangeOk r.first r.last with
      | false => exact ⟨r, List.Mem.head rs, rangeOk_false hr⟩
      | true =>
          have e : rangesOk (r :: rs) = (rangeOk r.first r.last && rangesOk rs) := rfl
          rw [e, hr] at h
          obtain ⟨x, hx, hb⟩ := rangesOk_false rs h
          exact ⟨x, List.Mem.tail r hx, hb⟩

theorem selectStep_iff (acc : Bool) (first last page : Nat) :
    selectStep acc first last page = true ↔ acc = true ∨ (first ≤ page ∧ page ≤ last) :=
  (or_true_iff _ _).trans
    ⟨fun h => h.elim Or.inl (fun h =>
        have h' := (and_true_iff _ _).mp h
        Or.inr ⟨of_decide_eq_true h'.1, of_decide_eq_true h'.2⟩),
      fun h => h.elim Or.inl (fun h =>
        Or.inr ((and_true_iff _ _).mpr ⟨decide_eq_true h.1, decide_eq_true h.2⟩))⟩

theorem selectFold_iff (page : Nat) : ∀ (acc : Bool) (rs : List PageRange),
    selectFold acc page rs = true ↔
      acc = true ∨ ∃ r, r ∈ rs ∧ r.first ≤ page ∧ page ≤ r.last
  | _, [] => ⟨Or.inl, fun h => h.elim id (fun ⟨_, hr, _⟩ => nomatch hr)⟩
  | acc, r :: rs => by
      have ih := selectFold_iff page (selectStep acc r.first r.last page) rs
      have hs := selectStep_iff acc r.first r.last page
      constructor
      · intro h
        cases ih.mp h with
        | inl hst =>
            cases hs.mp hst with
            | inl ha => exact Or.inl ha
            | inr hr => exact Or.inr ⟨r, List.Mem.head rs, hr⟩
        | inr hex =>
            obtain ⟨x, hx, hxr⟩ := hex
            exact Or.inr ⟨x, List.Mem.tail r hx, hxr⟩
      · intro h
        apply ih.mpr
        cases h with
        | inl ha => exact Or.inl (hs.mpr (Or.inl ha))
        | inr hex =>
            obtain ⟨x, hx, hxr⟩ := hex
            cases hx with
            | head _ => exact Or.inl (hs.mpr (Or.inr hxr))
            | tail _ hm => exact Or.inr ⟨x, hm, hxr⟩

/-- A page is printed exactly when no range is given or some range names it. -/
theorem pageSelected_iff (rs : List PageRange) (page : Nat) :
    pageSelected rs page = true ↔ rs = [] ∨ ∃ r, r ∈ rs ∧ r.first ≤ page ∧ page ≤ r.last :=
  (selectFold_iff page rs.isEmpty rs).trans
    ⟨fun h => h.elim (fun h => Or.inl ((isEmpty_true_iff rs).mp h)) Or.inr,
      fun h => h.elim (fun h => Or.inl ((isEmpty_true_iff rs).mpr h)) Or.inr⟩

theorem pickFrom_sound (rs : List PageRange) : ∀ (p n q : Nat), q ∈ pickFrom rs p n →
    p ≤ q ∧ q < p + n ∧ pageSelected rs q = true
  | _, 0, _, h => nomatch h
  | p, n + 1, q, h => by
      have tail : q ∈ pickFrom rs (p + 1) n →
          p ≤ q ∧ q < p + (n + 1) ∧ pageSelected rs q = true := fun h' =>
        have h3 := pickFrom_sound rs (p + 1) n q h'
        ⟨Nat.le_of_succ_le h3.1,
          Nat.lt_of_lt_of_le h3.2.1 (Nat.le_of_eq (Nat.add_right_comm p 1 n)), h3.2.2⟩
      by_cases hs : pageSelected rs p = true
      · have e : pickFrom rs p (n + 1) = p :: pickFrom rs (p + 1) n := if_pos hs
        rw [e] at h
        cases h with
        | head _ => exact ⟨Nat.le_refl p, Nat.lt_succ_of_le (Nat.le_add_right p n), hs⟩
        | tail _ h' => exact tail h'
      · have e : pickFrom rs p (n + 1) = pickFrom rs (p + 1) n := if_neg hs
        rw [e] at h
        exact tail h

theorem pickFrom_complete (rs : List PageRange) : ∀ (p n q : Nat), p ≤ q → q < p + n →
    pageSelected rs q = true → q ∈ pickFrom rs p n
  | p, 0, _, h1, h2, _ => absurd (Nat.lt_of_le_of_lt h1 h2) (Nat.lt_irrefl p)
  | p, n + 1, q, h1, h2, hq => by
      have tail : p + 1 ≤ q → q ∈ pickFrom rs (p + 1) n := fun h =>
        pickFrom_complete rs (p + 1) n q h
          (Nat.lt_of_lt_of_le h2 (Nat.le_of_eq (Nat.add_right_comm p n 1))) hq
      by_cases hs : pageSelected rs p = true
      · have e : pickFrom rs p (n + 1) = p :: pickFrom rs (p + 1) n := if_pos hs
        rw [e]
        cases Nat.eq_or_lt_of_le h1 with
        | inl he => subst he; exact List.Mem.head _
        | inr hl => exact List.Mem.tail p (tail hl)
      · have e : pickFrom rs p (n + 1) = pickFrom rs (p + 1) n := if_neg hs
        rw [e]
        cases Nat.eq_or_lt_of_le h1 with
        | inl he => subst he; exact absurd hq hs
        | inr hl => exact tail hl

theorem pickFrom_sorted (rs : List PageRange) : ∀ (p n : Nat),
    (pickFrom rs p n).Pairwise (· < ·)
  | _, 0 => List.Pairwise.nil
  | p, n + 1 => by
      by_cases hs : pageSelected rs p = true
      · have e : pickFrom rs p (n + 1) = p :: pickFrom rs (p + 1) n := if_pos hs
        rw [e]
        exact List.Pairwise.cons (fun q hq => (pickFrom_sound rs (p + 1) n q hq).1)
          (pickFrom_sorted rs (p + 1) n)
      · have e : pickFrom rs p (n + 1) = pickFrom rs (p + 1) n := if_neg hs
        rw [e]
        exact pickFrom_sorted rs (p + 1) n

theorem pickFrom_congr {rs rs' : List PageRange}
    (h : ∀ q, pageSelected rs q = pageSelected rs' q) : ∀ (p n : Nat),
    pickFrom rs p n = pickFrom rs' p n
  | _, 0 => rfl
  | p, n + 1 => by
      show (if pageSelected rs p = true then p :: pickFrom rs (p + 1) n
          else pickFrom rs (p + 1) n) =
        (if pageSelected rs' p = true then p :: pickFrom rs' (p + 1) n
          else pickFrom rs' (p + 1) n)
      rw [h p, pickFrom_congr h (p + 1) n]

theorem nodup_of_sorted : ∀ (l : List Nat), l.Pairwise (· < ·) → l.Nodup
  | [], _ => List.Pairwise.nil
  | a :: l, h => by
      cases h with
      | cons h t =>
          exact List.Pairwise.cons (fun x hx he => Nat.lt_irrefl x (he ▸ h x hx))
            (nodup_of_sorted l t)

theorem selectPages_pages {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) : rangesOk rs = true ∧ pickFrom rs 1 n = l ∧ l ≠ [] := by
  unfold selectPages at h
  by_cases hok : rangesOk rs = true
  · rw [if_pos hok] at h
    refine ⟨hok, ?_⟩
    revert h
    cases pickFrom rs 1 n with
    | nil => intro h; exact nomatch h
    | cons p t =>
        intro h
        have e : p :: t = l := Selection.pages.inj h
        exact ⟨e, fun hn => nomatch (e.trans hn)⟩
  · rw [if_neg hok] at h
    exact nomatch h

theorem selectPages_exceeds {rs : List PageRange} {n : Nat}
    (h : selectPages rs n = .exceedsPageCount) :
    rangesOk rs = true ∧ pickFrom rs 1 n = [] := by
  unfold selectPages at h
  by_cases hok : rangesOk rs = true
  · rw [if_pos hok] at h
    refine ⟨hok, ?_⟩
    revert h
    cases pickFrom rs 1 n with
    | nil => intro _; rfl
    | cons p t => intro h; exact nomatch h
  · rw [if_neg hok] at h
    exact nomatch h

theorem selectPages_syntax {rs : List PageRange} {n : Nat}
    (h : selectPages rs n = .syntaxError) : rangesOk rs = false := by
  unfold selectPages at h
  cases hok : rangesOk rs with
  | false => rfl
  | true =>
      rw [if_pos hok] at h
      revert h
      cases pickFrom rs 1 n with
      | nil => intro h; exact nomatch h
      | cons p t => intro h; exact nomatch h

theorem selectPages_of_bad {rs : List PageRange} {n : Nat} (h : rangesOk rs = false) :
    selectPages rs n = .syntaxError := by
  unfold selectPages
  rw [if_neg (fun h' => Bool.noConfusion (h.symm.trans h'))]

theorem selectPages_of_nil {rs : List PageRange} {n : Nat} (hok : rangesOk rs = true)
    (hnil : pickFrom rs 1 n = []) : selectPages rs n = .exceedsPageCount := by
  unfold selectPages
  rw [if_pos hok, hnil]

theorem selectPages_of_mem {rs : List PageRange} {n q : Nat} (hok : rangesOk rs = true)
    (hq : q ∈ pickFrom rs 1 n) : selectPages rs n = .pages (pickFrom rs 1 n) := by
  unfold selectPages
  rw [if_pos hok]
  revert hq
  cases pickFrom rs 1 n with
  | nil => intro hq; exact nomatch hq
  | cons p t => intro _; rfl

/-- The kernels' composition is the selection: `outcomeFields` over whether every range is
    well formed and the number of picked pages, decoded with the picked pages. -/
theorem selectPages_fields (rs : List PageRange) (n : Nat) :
    selectPages rs n =
      decodeSelection (outcomeFields (rangesOk rs) (pickFrom rs 1 n).length) (pickFrom rs 1 n) := by
  cases hok : rangesOk rs with
  | false => rw [selectPages_of_bad hok]; rfl
  | true =>
      unfold selectPages
      rw [if_pos hok]
      cases pickFrom rs 1 n with
      | nil => rfl
      | cons p t => rfl

/-! ### What is impossible: page ranges -/

/-- Every printed page is a page of the document: never 0, never past the last page. -/
theorem select_within {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) : ∀ p, p ∈ l → 1 ≤ p ∧ p ≤ n := by
  intro p hp
  have e := (selectPages_pages h).2.1
  rw [← e] at hp
  have h3 := pickFrom_sound rs 1 n p hp
  exact ⟨h3.1, Nat.le_of_lt_succ (Nat.lt_of_lt_of_le h3.2.1 (Nat.le_of_eq (Nat.add_comm 1 n)))⟩

/-- Pages are printed in document order, each later than the one before. -/
theorem select_document_order {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) : l.Pairwise (· < ·) := by
  have e := (selectPages_pages h).2.1
  rw [← e]
  exact pickFrom_sorted rs 1 n

/-- No page is printed twice. -/
theorem select_no_duplicates {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) : l.Nodup :=
  nodup_of_sorted l (select_document_order h)

/-- A selection that prints prints at least one page. -/
theorem select_nonempty {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) : l ≠ [] :=
  (selectPages_pages h).2.2

/-- The printed pages are exactly the document's pages that a range names (all of them when
    no range is given): a range is cut at the last page, never moved onto it. -/
theorem select_mem_iff {rs : List PageRange} {n : Nat} {l : List Nat}
    (h : selectPages rs n = .pages l) (p : Nat) :
    p ∈ l ↔ 1 ≤ p ∧ p ≤ n ∧ (rs = [] ∨ ∃ r, r ∈ rs ∧ r.first ≤ p ∧ p ≤ r.last) := by
  have e := (selectPages_pages h).2.1
  rw [← e]
  constructor
  · intro hp
    have h3 := pickFrom_sound rs 1 n p hp
    exact ⟨h3.1, Nat.le_of_lt_succ (Nat.lt_of_lt_of_le h3.2.1 (Nat.le_of_eq (Nat.add_comm 1 n))),
      (pageSelected_iff rs p).mp h3.2.2⟩
  · intro hp
    exact pickFrom_complete rs 1 n p hp.1
      (Nat.lt_of_lt_of_le (Nat.lt_succ_of_le hp.2.1) (Nat.le_of_eq (Nat.add_comm n 1)))
      ((pageSelected_iff rs p).mpr hp.2.2)

/-- With no ranges, every page of a non-empty document is printed. -/
theorem select_all_pages (n : Nat) (hn : 1 ≤ n) :
    ∃ l, selectPages [] n = .pages l ∧ ∀ p, 1 ≤ p → p ≤ n → p ∈ l := by
  have h1 : 1 ∈ pickFrom [] 1 n :=
    pickFrom_complete [] 1 n 1 (Nat.le_refl 1)
      (Nat.lt_of_lt_of_le (Nat.lt_succ_of_le hn) (Nat.le_of_eq (Nat.add_comm n 1)))
      ((pageSelected_iff [] 1).mpr (Or.inl rfl))
  have hs := selectPages_of_mem (rs := []) rfl h1
  exact ⟨_, hs, fun p hp1 hpn => (select_mem_iff hs p).mpr ⟨hp1, hpn, Or.inl rfl⟩⟩

/-- A range that starts at 0 or ends before it starts is refused, whatever else is asked. -/
theorem select_syntax_error {rs : List PageRange} {r : PageRange} (n : Nat) (hr : r ∈ rs)
    (hb : r.first = 0 ∨ r.last < r.first) : selectPages rs n = .syntaxError := by
  cases hok : rangesOk rs with
  | false => exact selectPages_of_bad hok
  | true =>
      have hw := (rangesOk_iff rs).mp hok r hr
      cases hb with
      | inl h0 =>
          have h1 : 1 ≤ r.first := hw.1
          rw [h0] at h1
          exact absurd h1 (Nat.not_succ_le_zero 0)
      | inr hl => exact absurd (Nat.lt_of_lt_of_le hl hw.2) (Nat.lt_irrefl _)

/-- A syntax error has a malformed range behind it. -/
theorem select_syntax_only_from_bad_range {rs : List PageRange} {n : Nat}
    (h : selectPages rs n = .syntaxError) :
    ∃ r, r ∈ rs ∧ (r.first = 0 ∨ r.last < r.first) :=
  rangesOk_false rs (selectPages_syntax h)

/-- A well-formed request is refused for its page count exactly when every range starts
    past the last page (or, with no ranges, the document has no page). -/
theorem select_exceeds_iff (rs : List PageRange) (n : Nat) :
    selectPages rs n = .exceedsPageCount ↔
      rangesOk rs = true ∧ (rs = [] → n = 0) ∧ ∀ r, r ∈ rs → n < r.first := by
  constructor
  · intro h
    have ⟨hok, hnil⟩ := selectPages_exceeds h
    refine ⟨hok, ?_, ?_⟩
    · intro he
      cases n with
      | zero => rfl
      | succ m =>
          have h1 : 1 ∈ pickFrom rs 1 (m + 1) :=
            pickFrom_complete rs 1 (m + 1) 1 (Nat.le_refl 1)
              (Nat.lt_of_lt_of_le (Nat.succ_lt_succ (Nat.succ_pos m))
                (Nat.le_of_eq (Nat.add_comm (m + 1) 1))) ((pageSelected_iff rs 1).mpr (Or.inl he))
          rw [hnil] at h1
          exact nomatch h1
    · intro r hr
      refine Nat.lt_of_not_le (fun hle => ?_)
      have hw := (rangesOk_iff rs).mp hok r hr
      have hm : r.first ∈ pickFrom rs 1 n :=
        pickFrom_complete rs 1 n r.first hw.1
          (Nat.lt_of_lt_of_le (Nat.lt_succ_of_le hle) (Nat.le_of_eq (Nat.add_comm n 1)))
          ((pageSelected_iff rs r.first).mpr
            (Or.inr ⟨r, hr, Nat.le_refl _, hw.2⟩))
      rw [hnil] at hm
      exact nomatch hm
  · intro ⟨hok, hz, hb⟩
    refine selectPages_of_nil hok (eq_nil_of_no_mem _ (fun q hq => ?_))
    have h3 := pickFrom_sound rs 1 n q hq
    have hqn : q ≤ n :=
      Nat.le_of_lt_succ (Nat.lt_of_lt_of_le h3.2.1 (Nat.le_of_eq (Nat.add_comm 1 n)))
    cases (pageSelected_iff rs q).mp h3.2.2 with
    | inl he =>
        have h0 := hz he
        rw [h0] at hqn
        exact Nat.not_succ_le_zero 0 (Nat.le_trans h3.1 hqn)
    | inr hex =>
        obtain ⟨r, hr, hrq, _⟩ := hex
        exact Nat.lt_irrefl _ (Nat.lt_of_lt_of_le (hb r hr) (Nat.le_trans hrq hqn))

/-- Ranges that all lie past the end of the document are refused, never answered with
    some other page. -/
theorem select_beyond_refused {rs : List PageRange} {n : Nat} (hok : rangesOk rs = true)
    (hne : rs ≠ []) (hb : ∀ r, r ∈ rs → n < r.first) :
    selectPages rs n = .exceedsPageCount :=
  (select_exceeds_iff rs n).mpr ⟨hok, fun h => absurd h hne, hb⟩

/-- Every refusal is JSON-RPC "Invalid params" (-32602). -/
theorem select_refusal_invalid_params (rs : List PageRange) (n : Nat) :
    (∃ l, selectPages rs n = .pages l) ∨ (selectPages rs n).refusal = some invalidParams := by
  cases h : selectPages rs n with
  | pages l => exact Or.inl ⟨l, rfl⟩
  | syntaxError => exact Or.inr rfl
  | exceedsPageCount => exact Or.inr rfl

theorem rangesOk_append : ∀ (a b : List PageRange),
    rangesOk (a ++ b) = (rangesOk a && rangesOk b)
  | [], _ => rfl
  | r :: a, b => by
      show (rangeOk r.first r.last && rangesOk (a ++ b)) =
        ((rangeOk r.first r.last && rangesOk a) && rangesOk b)
      rw [rangesOk_append a b]
      cases rangeOk r.first r.last <;> rfl

theorem pageSelected_append_comm (a b : List PageRange) (q : Nat) :
    pageSelected (a ++ b) q = pageSelected (b ++ a) q := by
  have side : ∀ (x y : List PageRange), pageSelected (x ++ y) q = true →
      pageSelected (y ++ x) q = true := fun x y h =>
    (pageSelected_iff (y ++ x) q).mpr
      (((pageSelected_iff (x ++ y) q).mp h).elim
        (fun he => Or.inl (append_nil_comm x y he))
        (fun ⟨r, hr, hq⟩ => Or.inr ⟨r, mem_append_comm hr, hq⟩))
  exact bool_eq_of_iff ⟨side a b, side b a⟩

/-- Pages are printed in document order, not in the order specified: the request order of
    the ranges does not change the selection. -/
theorem select_order_independent (a b : List PageRange) (n : Nat) :
    selectPages (a ++ b) n = selectPages (b ++ a) n := by
  unfold selectPages
  rw [rangesOk_append, rangesOk_append, and_comm' (rangesOk a) (rangesOk b),
    pickFrom_congr (fun q => pageSelected_append_comm a b q) 1 n]

/-- The rules on concrete requests: ranges out of order and overlapping; an open end; a
    range cut at the last page while another lies past it; a range wholly past the end; a
    reversed range; page 0; and no ranges. -/
theorem select_examples :
    selectPages [⟨5, 5⟩, ⟨1, 3⟩, ⟨2, 2⟩] 10 = .pages [1, 2, 3, 5] ∧
      selectPages [⟨2, maxPage⟩] 4 = .pages [2, 3, 4] ∧
      selectPages [⟨2, 7⟩, ⟨9, 9⟩] 3 = .pages [2, 3] ∧
      selectPages [⟨5, 9⟩] 3 = .exceedsPageCount ∧
      selectPages [⟨3, 1⟩] 10 = .syntaxError ∧
      selectPages [⟨0, 2⟩] 10 = .syntaxError ∧
      selectPages [] 3 = .pages [1, 2, 3] :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩


/-! ### Paper geometry -/

/-- PDF default user space: 72 units (points) per inch. -/
def pointsPerInch : Nat := 72

/-- Lengths are micro-inches and points micro-points; the scale is in millionths. -/
def unitsPerWhole : Nat := 1000000

/-- `scale` 0.1 and 2, in millionths. -/
def scaleMin : Nat := 100000
def scaleMax : Nat := 2000000

/-- 2^64: every point value the PDF writer receives fits in 64 bits. -/
def u64Bound : Nat := 18446744073709551616

/-- 1 cm in micro-inches, rounded to the nearest (`default_margin_is_one_cm`). -/
def defaultMargin : Nat := 393701

/-- The geometry parameters of `Page.printToPDF`, lengths in micro-inches as sent (the
    width and height of the paper held in portrait), the scale in millionths. -/
structure PaperRequest where
  paperWidth : Nat
  paperHeight : Nat
  landscape : Bool
  marginTop : Nat
  marginRight : Nat
  marginBottom : Nat
  marginLeft : Nat
  scale : Nat

/-- Every parameter left out: US Letter, portrait, 1 cm margins, scale 1. -/
def defaultRequest : PaperRequest :=
  { paperWidth := 8500000, paperHeight := 11000000, landscape := false,
    marginTop := defaultMargin, marginRight := defaultMargin,
    marginBottom := defaultMargin, marginLeft := defaultMargin, scale := 1000000 }

/-- The printed sheet, in micro-points: the `MediaBox` size, the margins (each on its named
    edge of the sheet as printed), the content box and the scale. -/
structure Sheet where
  width : Nat
  height : Nat
  top : Nat
  right : Nat
  bottom : Nat
  left : Nat
  contentWidth : Nat
  contentHeight : Nat
  scale : Nat

/-- Inches to points: a micro-inch is exactly 72 micro-points. -/
def toPoints (microIn : Nat) : Nat := microIn * pointsPerInch

/-- The sheet as printed: `landscape` turns the paper, so width and height swap. -/
def orient (landscape : Bool) (width height : Nat) : Nat × Nat :=
  match landscape with
  | false => (width, height)
  | true => (height, width)

/-- Width and height of the sheet as printed, in micro-inches. -/
def sideW (r : PaperRequest) : Nat := (orient r.landscape r.paperWidth r.paperHeight).1
def sideH (r : PaperRequest) : Nat := (orient r.landscape r.paperWidth r.paperHeight).2

/-- The request is printable: scale within `[0.1, 2]`, the margins of each axis leave a
    non-empty content box on the sheet as printed, and the sheet's points fit in 64 bits. -/
abbrev sheetOk (r : PaperRequest) : Prop :=
  scaleMin ≤ r.scale ∧ r.scale ≤ scaleMax ∧
    r.marginLeft + r.marginRight < sideW r ∧ r.marginTop + r.marginBottom < sideH r ∧
    toPoints (sideW r) < u64Bound ∧ toPoints (sideH r) < u64Bound

/-- The sheet a printable request is printed on. -/
def sheetBody (r : PaperRequest) : Sheet :=
  { width := toPoints (sideW r), height := toPoints (sideH r),
    top := toPoints r.marginTop, right := toPoints r.marginRight,
    bottom := toPoints r.marginBottom, left := toPoints r.marginLeft,
    contentWidth := toPoints (sideW r - (r.marginLeft + r.marginRight)),
    contentHeight := toPoints (sideH r - (r.marginTop + r.marginBottom)),
    scale := r.scale }

/-- The sheet, or `none` for a request refused with -32602. -/
def sheetOf (r : PaperRequest) : Option Sheet :=
  if sheetOk r then some (sheetBody r) else none

/-! ### Paper geometry: the kernels' fields -/

/-- `scale` is within `[0.1, 2]` (millionths). -/
def scaleOk (s : Nat) : Bool := decide (scaleMin ≤ s) && decide (s ≤ scaleMax)

/-- The content extent of one axis: `(true, side - (a + b))` when the two margins leave
    room, else `(false, 0)`. -/
def contentFields (side a b : Nat) : Bool × Nat :=
  if a + b < side then (true, side - (a + b)) else (false, 0)

/-- Micro-inches to micro-points, `(false, 0)` when the result does not fit in 64 bits. -/
def pointsFields (microIn : Nat) : Bool × Nat :=
  if toPoints microIn < u64Bound then (true, toPoints microIn) else (false, 0)

/-- The sheet as production composes the kernels. -/
def sheetFromFields (r : PaperRequest) : Option Sheet :=
  if (scaleOk r.scale && (contentFields (sideW r) r.marginLeft r.marginRight).1 &&
      (contentFields (sideH r) r.marginTop r.marginBottom).1 &&
      (pointsFields (sideW r)).1 && (pointsFields (sideH r)).1) = true then
    some
      { width := (pointsFields (sideW r)).2, height := (pointsFields (sideH r)).2,
        top := (pointsFields r.marginTop).2, right := (pointsFields r.marginRight).2,
        bottom := (pointsFields r.marginBottom).2, left := (pointsFields r.marginLeft).2,
        contentWidth := (pointsFields (contentFields (sideW r) r.marginLeft r.marginRight).2).2,
        contentHeight :=
          (pointsFields (contentFields (sideH r) r.marginTop r.marginBottom).2).2,
        scale := r.scale }
  else none

/-! ### Paper geometry: arithmetic -/

theorem toPoints_add (a b : Nat) : toPoints (a + b) = toPoints a + toPoints b := by
  unfold toPoints
  rw [Nat.mul_comm, Nat.left_distrib, Nat.mul_comm pointsPerInch a,
    Nat.mul_comm pointsPerInch b]

theorem toPoints_le {a b : Nat} (h : a ≤ b) : toPoints a ≤ toPoints b :=
  Nat.mul_le_mul_right pointsPerInch h

theorem toPoints_lt {a b : Nat} (h : a < b) : toPoints a < toPoints b := by
  have h1 : toPoints (a + 1) ≤ toPoints b := toPoints_le h
  have e : toPoints (a + 1) = toPoints a + 72 := Nat.succ_mul a pointsPerInch
  rw [e] at h1
  exact Nat.lt_of_lt_of_le (Nat.lt_add_of_pos_right (show 0 < 72 by decide)) h1

theorem toPoints_pos {a : Nat} (h : 0 < a) : 0 < toPoints a := toPoints_lt h

theorem sub_pos_of_lt' {a b : Nat} (h : a < b) : 0 < b - a := by
  cases hd : b - a with
  | zero =>
      have e := Arith.sub_add_cancel b a (Nat.le_of_lt h)
      rw [hd, Nat.zero_add] at e
      rw [e] at h
      exact absurd h (Nat.lt_irrefl _)
  | succ k => exact Nat.succ_pos k

/-- The content box and the two margins of an axis fill the side exactly. -/
theorem fill_axis {side a b : Nat} (h : a + b < side) :
    toPoints a + toPoints (side - (a + b)) + toPoints b = toPoints side := by
  rw [← toPoints_add, ← toPoints_add, Nat.add_comm a (side - (a + b)), Nat.add_assoc,
    Arith.sub_add_cancel side (a + b) (Nat.le_of_lt h)]

theorem sheetOf_some {r : PaperRequest} {s : Sheet} (h : sheetOf r = some s) :
    sheetOk r ∧ sheetBody r = s := by
  unfold sheetOf at h
  by_cases hc : sheetOk r
  · rw [if_pos hc] at h
    exact ⟨hc, Option.some.inj h⟩
  · rw [if_neg hc] at h
    exact nomatch h

theorem sheetOf_none {r : PaperRequest} (h : ¬ sheetOk r) : sheetOf r = none := by
  unfold sheetOf
  rw [if_neg h]

/-! ### Paper geometry: the kernels' composition is the sheet -/

theorem scaleOk_iff (s : Nat) : scaleOk s = true ↔ scaleMin ≤ s ∧ s ≤ scaleMax :=
  (and_true_iff _ _).trans
    ⟨fun h => ⟨of_decide_eq_true h.1, of_decide_eq_true h.2⟩,
      fun h => ⟨decide_eq_true h.1, decide_eq_true h.2⟩⟩

theorem contentFields_of_lt {side a b : Nat} (h : a + b < side) :
    contentFields side a b = (true, side - (a + b)) := if_pos h

theorem contentFields_fst {side a b : Nat} (h : (contentFields side a b).1 = true) :
    a + b < side := by
  by_cases hc : a + b < side
  · exact hc
  · have e : contentFields side a b = (false, 0) := if_neg hc
    rw [e] at h
    exact Bool.noConfusion h

theorem pointsFields_of_lt {x : Nat} (h : toPoints x < u64Bound) :
    pointsFields x = (true, toPoints x) := if_pos h

theorem pointsFields_fst {x : Nat} (h : (pointsFields x).1 = true) : toPoints x < u64Bound := by
  by_cases hc : toPoints x < u64Bound
  · exact hc
  · have e : pointsFields x = (false, 0) := if_neg hc
    rw [e] at h
    exact Bool.noConfusion h

theorem fields_ok {r : PaperRequest}
    (h : (scaleOk r.scale && (contentFields (sideW r) r.marginLeft r.marginRight).1 &&
      (contentFields (sideH r) r.marginTop r.marginBottom).1 &&
      (pointsFields (sideW r)).1 && (pointsFields (sideH r)).1) = true) : sheetOk r := by
  have h5 := (and_true_iff _ _).mp h
  have h4 := (and_true_iff _ _).mp h5.1
  have h3 := (and_true_iff _ _).mp h4.1
  have h2 := (and_true_iff _ _).mp h3.1
  have hs := (scaleOk_iff r.scale).mp h2.1
  exact ⟨hs.1, hs.2, contentFields_fst h2.2, contentFields_fst h3.2, pointsFields_fst h4.2,
    pointsFields_fst h5.2⟩

/-- The kernels' composition computes the sheet: production's decision path is `sheetOf`. -/
theorem sheet_fields (r : PaperRequest) : sheetFromFields r = sheetOf r := by
  unfold sheetFromFields sheetOf
  by_cases hc : sheetOk r
  · have ⟨h1, h2, h3, h4, h5, h6⟩ := hc
    have hfit : ∀ x, x ≤ sideW r → toPoints x < u64Bound := fun x hx =>
      Nat.lt_of_le_of_lt (toPoints_le hx) h5
    have hfitH : ∀ x, x ≤ sideH r → toPoints x < u64Bound := fun x hx =>
      Nat.lt_of_le_of_lt (toPoints_le hx) h6
    have hl : r.marginLeft ≤ sideW r :=
      Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) h3)
    have hr : r.marginRight ≤ sideW r :=
      Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_left _ _) h3)
    have ht : r.marginTop ≤ sideH r :=
      Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) h4)
    have hb : r.marginBottom ≤ sideH r :=
      Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_left _ _) h4)
    have hs : scaleOk r.scale = true := (scaleOk_iff r.scale).mpr ⟨h1, h2⟩
    rw [if_pos hc, hs, contentFields_of_lt h3, contentFields_of_lt h4,
      pointsFields_of_lt h5, pointsFields_of_lt h6,
      pointsFields_of_lt (hfit _ hl), pointsFields_of_lt (hfit _ hr),
      pointsFields_of_lt (hfitH _ ht), pointsFields_of_lt (hfitH _ hb),
      pointsFields_of_lt (hfit _ (Nat.sub_le _ _)), pointsFields_of_lt (hfitH _ (Nat.sub_le _ _))]
    rfl
  · rw [if_neg hc, if_neg (fun h => hc (fields_ok h))]

/-! ### What is impossible: paper geometry -/

/-- One inch is 72 points (`toPoints` of a million micro-inches is 72 million micro-points);
    US Letter is 612 by 792 points. -/
theorem points_per_inch :
    toPoints unitsPerWhole = 72 * unitsPerWhole ∧ toPoints 8500000 = 612 * unitsPerWhole ∧
      toPoints 11000000 = 792 * unitsPerWhole :=
  ⟨rfl, rfl, rfl⟩

/-- The default margin is 1 cm = 1/2.54 in, rounded to the nearest micro-inch:
    `|393701 × 2.54 - 10^6| ≤ 1.27`, i.e. within half a micro-inch. -/
theorem default_margin_is_one_cm :
    100000000 ≤ defaultMargin * 254 + 127 ∧ defaultMargin * 254 ≤ 100000000 + 127 :=
  ⟨by decide, by decide⟩

/-- Every parameter left out prints US Letter (612 × 792 pt) with 1 cm margins at scale 1. -/
theorem sheet_default :
    sheetOf defaultRequest =
      some
        { width := 612000000, height := 792000000, top := 28346472, right := 28346472,
          bottom := 28346472, left := 28346472, contentWidth := 555307056,
          contentHeight := 735307056, scale := 1000000 } := by
  unfold sheetOf
  rw [if_pos ⟨by decide, by decide, by decide, by decide, by decide, by decide⟩]
  rfl

/-- `landscape` is exactly the paper turned: width and height swap, nothing else changes. -/
theorem sheet_landscape_swaps (r : PaperRequest) :
    sheetOf { r with landscape := true } =
      sheetOf
        { r with landscape := false, paperWidth := r.paperHeight,
                 paperHeight := r.paperWidth } := rfl

/-- In portrait the sheet is the paper as sent. -/
theorem sheet_portrait {r : PaperRequest} {s : Sheet} (hl : r.landscape = false)
    (h : sheetOf r = some s) :
    s.width = toPoints r.paperWidth ∧ s.height = toPoints r.paperHeight := by
  have e := (sheetOf_some h).2
  rw [← e]
  unfold sheetBody sideW sideH
  rw [hl]
  exact ⟨rfl, rfl⟩

/-- In landscape the sheet's width is the paper's height and its height the paper's width. -/
theorem sheet_landscape {r : PaperRequest} {s : Sheet} (hl : r.landscape = true)
    (h : sheetOf r = some s) :
    s.width = toPoints r.paperHeight ∧ s.height = toPoints r.paperWidth := by
  have e := (sheetOf_some h).2
  rw [← e]
  unfold sheetBody sideW sideH
  rw [hl]
  exact ⟨rfl, rfl⟩

/-- The scale of a printed sheet is the requested one, within `[0.1, 2]`. -/
theorem sheet_scale_bounds {r : PaperRequest} {s : Sheet} (h : sheetOf r = some s) :
    scaleMin ≤ s.scale ∧ s.scale ≤ scaleMax ∧ s.scale = r.scale := by
  have ⟨hc, e⟩ := sheetOf_some h
  rw [← e]
  exact ⟨hc.1, hc.2.1, rfl⟩

/-- A scale outside `[0.1, 2]` is refused. -/
theorem sheet_refuses_scale {r : PaperRequest} (h : r.scale < scaleMin ∨ scaleMax < r.scale) :
    sheetOf r = none :=
  sheetOf_none (fun hc => h.elim
    (fun h => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le h hc.1))
    (fun h => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le h hc.2.1)))

/-- The margins of a printed sheet never reach its edges: each axis keeps a content box. -/
theorem sheet_margins_within {r : PaperRequest} {s : Sheet} (h : sheetOf r = some s) :
    s.left + s.right < s.width ∧ s.top + s.bottom < s.height := by
  have ⟨hc, e⟩ := sheetOf_some h
  rw [← e]
  show toPoints r.marginLeft + toPoints r.marginRight < toPoints (sideW r) ∧
    toPoints r.marginTop + toPoints r.marginBottom < toPoints (sideH r)
  rw [← toPoints_add, ← toPoints_add]
  exact ⟨toPoints_lt hc.2.2.1, toPoints_lt hc.2.2.2.1⟩

/-- Margins and content box fill each side exactly, and the content box is not empty. -/
theorem sheet_content_fills {r : PaperRequest} {s : Sheet} (h : sheetOf r = some s) :
    s.left + s.contentWidth + s.right = s.width ∧
      s.top + s.contentHeight + s.bottom = s.height ∧
      0 < s.contentWidth ∧ 0 < s.contentHeight := by
  have ⟨hc, e⟩ := sheetOf_some h
  rw [← e]
  exact ⟨fill_axis hc.2.2.1, fill_axis hc.2.2.2.1, toPoints_pos (sub_pos_of_lt' hc.2.2.1),
    toPoints_pos (sub_pos_of_lt' hc.2.2.2.1)⟩

/-- Margins that meet or pass the sheet's width or height (as printed) are refused. -/
theorem sheet_refuses_margins {r : PaperRequest}
    (h : sideW r ≤ r.marginLeft + r.marginRight ∨ sideH r ≤ r.marginTop + r.marginBottom) :
    sheetOf r = none :=
  sheetOf_none (fun hc => h.elim
    (fun h => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le hc.2.2.1 h))
    (fun h => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le hc.2.2.2.1 h)))

/-- A paper side of zero is refused, in either orientation. -/
theorem sheet_refuses_empty_paper {r : PaperRequest}
    (h : r.paperWidth = 0 ∨ r.paperHeight = 0) : sheetOf r = none := by
  apply sheet_refuses_margins
  unfold sideW sideH
  cases hl : r.landscape with
  | false =>
      cases h with
      | inl h0 => exact Or.inl (by show r.paperWidth ≤ _; rw [h0]; exact Nat.zero_le _)
      | inr h0 => exact Or.inr (by show r.paperHeight ≤ _; rw [h0]; exact Nat.zero_le _)
  | true =>
      cases h with
      | inl h0 => exact Or.inr (by show r.paperWidth ≤ _; rw [h0]; exact Nat.zero_le _)
      | inr h0 => exact Or.inl (by show r.paperHeight ≤ _; rw [h0]; exact Nat.zero_le _)

/-- Every length of a printed sheet fits in 64 bits. -/
theorem sheet_fits {r : PaperRequest} {s : Sheet} (h : sheetOf r = some s) :
    s.width < u64Bound ∧ s.height < u64Bound ∧ s.left < u64Bound ∧ s.right < u64Bound ∧
      s.top < u64Bound ∧ s.bottom < u64Bound := by
  have hw := sheet_margins_within h
  have ⟨hc, e⟩ := sheetOf_some h
  have hW : s.width < u64Bound := by rw [← e]; exact hc.2.2.2.2.1
  have hH : s.height < u64Bound := by rw [← e]; exact hc.2.2.2.2.2
  exact ⟨hW, hH,
    Nat.lt_of_le_of_lt (Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) hw.1)) hW,
    Nat.lt_of_le_of_lt (Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_left _ _) hw.1)) hW,
    Nat.lt_of_le_of_lt (Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) hw.2)) hH,
    Nat.lt_of_le_of_lt (Nat.le_of_lt (Nat.lt_of_le_of_lt (Nat.le_add_left _ _) hw.2)) hH⟩

/-- The rules on concrete requests: landscape A4 with no margins at scale 2, and the
    refusals for scale 3, scale 0.05, margins of 5 in on 8.5 in paper, and a zero width. -/
theorem sheet_examples :
    sheetOf
        { paperWidth := 8270000, paperHeight := 11690000, landscape := true,
          marginTop := 0, marginRight := 0, marginBottom := 0, marginLeft := 0,
          scale := 2000000 } =
      some
        { width := 841680000, height := 595440000, top := 0, right := 0, bottom := 0,
          left := 0, contentWidth := 841680000, contentHeight := 595440000,
          scale := 2000000 } ∧
      sheetOf { defaultRequest with scale := 3000000 } = none ∧
      sheetOf { defaultRequest with scale := 50000 } = none ∧
      sheetOf { defaultRequest with marginLeft := 5000000, marginRight := 5000000 } = none ∧
      sheetOf { defaultRequest with paperWidth := 0 } = none :=
  ⟨by unfold sheetOf; rw [if_pos ⟨by decide, by decide, by decide, by decide, by decide,
      by decide⟩]; rfl,
    sheet_refuses_scale (Or.inr (by decide)),
    sheet_refuses_scale (Or.inl (by decide)),
    sheet_refuses_margins (Or.inl (by decide)),
    sheet_refuses_empty_paper (Or.inl rfl)⟩

end PrintPdf

end MoliSpec
