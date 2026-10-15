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

/-! ## Flex layout: resolving flexible lengths (CSS Flexbox 9.7) (G1)

`src/layout/flex.rs` (`resolve_line`, `layout_flex`, `Item::boxed`, `apply_flex`) sizes the
items of each flex line. This section states what one line's resolution must compute, in
integer layout units, and as theorems what must never happen: an item that ends below its used
min main size (so below zero) or above a max main size that is not below its min, a growing
line pushed past its room (a grow that exceeds the free space), a shrinking line left
overflowing when shrinking can make it fit, a share of the free space that is not proportional
to its flex grow factor (growing) or to its flex shrink factor times its flex base size
(shrinking) to within one unit, an automatic minimum size above a definite max size, and
painted widths that leave gaps or overlaps.

Sources, each read as the rule it states:
* CSS Flexbox 9.7 "Resolving Flexible Lengths", steps 1 to 6: the used flex factor (grow when
  the outer hypothetical sizes sum to less than the inner main size, shrink otherwise); the
  inflexible items frozen at their hypothetical main size (flex factor zero; growing with a
  flex base size above the hypothetical size; shrinking with one below it); the initial free
  space ("For frozen items, use their outer target main size; for other items, use their
  outer flex base size"); 5b ("If the sum of the unfrozen flex items' flex factors is less
  than one, multiply the initial free space by this sum. If the magnitude of this value is
  less than the magnitude of the remaining free space, use this as the remaining free space");
  5c (growing: a fraction of the remaining free space proportional to the flex grow factor;
  shrinking: "multiply its flex shrink factor by its inner flex base size ... Set the item's
  target main size to its flex base size minus a fraction of the absolute value of the
  remaining free space proportional to the ratio. Note this may result in a negative inner
  main size; it will be corrected in the next step"); 5d ("Clamp each non-frozen item's target
  main size by its used min and max main sizes and floor its content-box size at zero"); 5e
  (zero total violation freezes all items, positive the min violations, negative the max
  violations).
* CSS Flexbox 9.2 step 3: "The hypothetical main size is the item's flex base size clamped
  according to its used min and max main sizes (and flooring the content box size at zero)."
* CSS Flexbox 4.5: "the used value of a main axis automatic minimum size on a flex item that
  is not a scroll container is a content-based minimum size; for scroll containers the
  automatic minimum size is zero"; the content-based minimum size is the smaller of the
  specified size suggestion and the content size suggestion, "In all cases, the size is
  clamped by the maximum main size if it's definite."
* CSS 2.1 10.4: when the min and max conflict, the min wins.
* CSS Box Alignment 3 8 (gaps): gutters are fixed space between adjacent items.
* Chromium `LayoutUnit`: lengths in 1/64 px (`kFixedPointDenominator = 64`).

Deliberate readings:
* Lengths are layout units of 1/64 px, flex factors millionths (`factorOne` is a factor of
  one). The flex factors' CSS numbers are rounded to the nearest millionth.
* A line is given by its room `cap`, the container's inner main size plus the magnitude of
  every negative outer contribution (a negative margin), and its fixed space `fixed`, the gaps
  plus every positive margin, border and padding along the main axis; the free space is then
  `cap - fixed - Σ sizes`, signs kept, so negative margins are honoured.
* CSS distributes real numbers; here the remaining free space `R` is distributed by cumulative
  rounding in line order: the items up to cumulative weight `P` of a total `T` receive
  `round(R * P / T)` (halves up, `pre`), and each item the difference of consecutive cumulative
  parts (`shareOf`). The shares add up to `R` exactly (`roundShares_sum_eq`) and each is within
  one unit of `R * w / T` (`share_proportional`). Chromium rounds each item's share on its own
  (`LayoutUnit::FromFloatRound`); the two differ by less than one unit per item.
* The 5b product and the scaled flex shrink factor are rounded down to whole units.
* The magnitude of the free space is saturated at `freeCap` (`2^32 - 1` units, about
  67,108,863 px). A round whose weights total more than `freeCap` divides every weight by
  one common divisor (`divisorOf`), which is one whenever the total fits; the exactness
  theorems state the bounds under which no saturation or division happens.
* A line is painted on whole pixels by snapping edges, not sizes: the edge at unit `u` is
  pixel `round(u / 64)`, halves up (`pxSnap`), and an item's painted width is the difference of
  its snapped edges, so the painted widths add up to the snapped line (`px_widths_sum`) and
  each is within one pixel of its size (`px_width_close`).
* The loop of step 5 runs at most once per item: every pass freezes at least one item
  (`round_progress`, `resolve_freezes_all`).

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its field function here. The loops (over the
items of a line, and the passes of step 5) stay in Rust and are exactly the recursions
`initSlots`, `withShares`, `roundStep` and `resolve` below. `Option` bounds are passed as a
flag and a value; lengths are `u64` units, at most `freeCap`.
* `flex_clamp(value: u64, lo: u64, has_hi: bool, hi: u64) -> u64` is `clampSize`.
* `flex_auto_min(content: u64, has_spec: bool, spec: u64, has_max: bool, max: u64,
  scroll: bool) -> u64` is `autoMin`.
* `flex_inflexible(grow: bool, factor: u32, base: u64, hypo: u64) -> bool` is `inflexible`.
* `flex_free(cap: u64, used: u64) -> (bool, u32)` is `freeFields` (step 1 with the
  hypothetical sizes, steps 4 and 5b with the frozen targets and flex base sizes).
* `flex_limit_free(rem: u32, initial: u32, factor_sum: u64) -> u32` is `limitFree`.
* `flex_raw_weight(grow: bool, factor: u32, base: u32) -> u64` is `rawWeight`.
* `flex_reduce(weight: u64, total: u64) -> (bool, u32)` is `reduceFields`.
* `flex_share(free: u32, before: u32, weight: u32, total: u32) -> (bool, u32)` is
  `shareFields`.
* `flex_target(grow: bool, base: u64, share: u64, lo: u64, has_hi: bool, hi: u64)
  -> (u64, u64, u64)` is `targetFields`.
* `flex_freeze(sum_min: u64, sum_max: u64, vmin: u64, vmax: u64) -> bool` is `freezeRule`.
* `flex_px(units: u64) -> u64` is `pxSnap`.
-/

namespace Flex

/-! ### Arithmetic facts (no `propext`) -/

theorem absorb (a b : Nat) : a + (b - a) = b + (a - b) := by
  cases Nat.le_total a b with
  | inl h =>
      rw [Arith.sub_eq_zero_of_le a b h, Nat.add_zero, Nat.add_comm]
      exact Arith.sub_add_cancel b a h
  | inr h =>
      rw [Arith.sub_eq_zero_of_le b a h, Nat.add_zero, Nat.add_comm b]
      exact (Arith.sub_add_cancel a b h).symm

theorem one_sided (a b : Nat) : a - b = 0 ∨ b - a = 0 := by
  cases Nat.le_total a b with
  | inl h => exact Or.inl (Arith.sub_eq_zero_of_le a b h)
  | inr h => exact Or.inr (Arith.sub_eq_zero_of_le b a h)

theorem le_of_add_le_add_left' {a b : Nat} (c : Nat) (h : c + a ≤ c + b) : a ≤ b := by
  rw [Nat.add_comm c a, Nat.add_comm c b] at h
  exact Arith.le_of_add_le_add_right c h

theorem div_mul_le' (x q : Nat) (hq : 0 < q) : x / q * q ≤ x := by
  have h := Arith.div_add_mod x q hq
  rw [Nat.mul_comm]
  have h2 : q * (x / q) ≤ q * (x / q) + x % q := Nat.le_add_right _ _
  rw [h] at h2
  exact h2

theorem lt_div_succ_mul (x q : Nat) (hq : 0 < q) : x < (x / q + 1) * q := by
  have h := Arith.div_add_mod x q hq
  have hm : x % q < q := Nat.mod_lt x hq
  have h2 : q * (x / q) + x % q < q * (x / q) + q := Nat.add_lt_add_left hm _
  rw [h] at h2
  rw [Nat.mul_comm, Nat.mul_add, Nat.mul_one]
  exact h2

theorem le_div_of_mul_le {k q x : Nat} (hq : 0 < q) (h : k * q ≤ x) : k ≤ x / q := by
  apply Nat.le_of_not_lt
  intro hlt
  have h1 : (x / q + 1) * q ≤ k * q := Nat.mul_le_mul_right q hlt
  exact Nat.lt_irrefl x (Nat.lt_of_lt_of_le (lt_div_succ_mul x q hq) (Nat.le_trans h1 h))

theorem div_le_of_lt_mul {k q x : Nat} (hq : 0 < q) (h : x < (k + 1) * q) : x / q ≤ k := by
  apply Nat.le_of_not_lt
  intro hlt
  have h1 : (k + 1) * q ≤ x / q * q := Nat.mul_le_mul_right q hlt
  exact Nat.lt_irrefl x (Nat.lt_of_lt_of_le h (Nat.le_trans h1 (div_mul_le' x q hq)))

theorem div_unique {k q x : Nat} (hq : 0 < q) (h1 : k * q ≤ x) (h2 : x < (k + 1) * q) :
    x / q = k :=
  Nat.le_antisymm (div_le_of_lt_mul hq h2) (le_div_of_mul_le hq h1)

theorem div_mono {a b : Nat} (q : Nat) (hq : 0 < q) (h : a ≤ b) : a / q ≤ b / q :=
  le_div_of_mul_le hq (Nat.le_trans (div_mul_le' a q hq) h)

theorem half_lt (T : Nat) (hT : 0 < T) : T / 2 < T := by
  apply Nat.lt_of_not_le
  intro h
  have h1 : T * 2 ≤ T / 2 * 2 := Nat.mul_le_mul_right 2 h
  have h2 : T * 2 ≤ T := Nat.le_trans h1 (div_mul_le' T 2 (by decide))
  have h3 : T * 2 = T + T := by rw [Nat.mul_succ, Nat.mul_one]
  rw [h3] at h2
  have h4 : T + T ≤ T + 0 := h2
  have h5 : T ≤ 0 := le_of_add_le_add_left' T h4
  exact Nat.lt_irrefl 0 (Nat.lt_of_lt_of_le hT h5)

theorem add_mul' (x y q : Nat) : (x + y) * q = x * q + y * q := by
  rw [Nat.mul_comm, Nat.mul_add, Nat.mul_comm q x, Nat.mul_comm q y]

theorem div_one' (w : Nat) : w / 1 = w :=
  div_unique (by decide) (Nat.le_of_eq (Nat.mul_one w)) (by rw [Nat.mul_one]; exact Nat.lt_succ_self w)

theorem div_add_le (a b q : Nat) (hq : 0 < q) : a / q + b / q ≤ (a + b) / q := by
  apply le_div_of_mul_le hq
  rw [add_mul']
  exact Nat.add_le_add (div_mul_le' a q hq) (div_mul_le' b q hq)

/-! ### Units and bounds -/

/-- Flex factors (`flex-grow`, `flex-shrink`) are carried in millionths: `1` is `1000000`. -/
def factorOne : Nat := 1000000

/-- The largest free space, distribution weight or weight total a kernel takes (`u32::MAX`). -/
def freeCap : Nat := 4294967295

/-! ### Min and max (CSS 2.1 10.4; CSS Flexbox 9.7 step 5d) -/

/-- `v` limited by an optional maximum. -/
def capAt (hi : Option Nat) (v : Nat) : Nat :=
  match hi with
  | none => v
  | some h => if v ≤ h then v else h

/-- `v` clamped to `[lo, hi]`; when the bounds cross, the minimum wins (CSS 2.1 10.4). -/
def clampSize (lo : Nat) (hi : Option Nat) (v : Nat) : Nat :=
  if lo ≤ capAt hi v then capAt hi v else lo

theorem capAt_le (hi : Option Nat) (v : Nat) : capAt hi v ≤ v := by
  cases hi with
  | none => exact Nat.le_refl v
  | some h =>
      show (if v ≤ h then v else h) ≤ v
      by_cases hv : v ≤ h
      · rw [if_pos hv]; exact Nat.le_refl v
      · rw [if_neg hv]; exact Nat.le_of_lt (Nat.lt_of_not_le hv)

theorem capAt_le_some (h v : Nat) : capAt (some h) v ≤ h := by
  show (if v ≤ h then v else h) ≤ h
  by_cases hv : v ≤ h
  · rw [if_pos hv]; exact hv
  · rw [if_neg hv]; exact Nat.le_refl h

theorem capAt_mono (hi : Option Nat) {v w : Nat} (hvw : v ≤ w) : capAt hi v ≤ capAt hi w := by
  cases hi with
  | none => exact hvw
  | some h =>
      show (if v ≤ h then v else h) ≤ (if w ≤ h then w else h)
      by_cases hw : w ≤ h
      · rw [if_pos hw, if_pos (Nat.le_trans hvw hw)]; exact hvw
      · rw [if_neg hw]
        by_cases hv : v ≤ h
        · rw [if_pos hv]; exact hv
        · rw [if_neg hv]; exact Nat.le_refl h

theorem clamp_ge_lo (lo : Nat) (hi : Option Nat) (v : Nat) : lo ≤ clampSize lo hi v := by
  unfold clampSize
  by_cases h : lo ≤ capAt hi v
  · rw [if_pos h]; exact h
  · rw [if_neg h]; exact Nat.le_refl lo

theorem clamp_le_hi (lo h v : Nat) (hlo : lo ≤ h) : clampSize lo (some h) v ≤ h := by
  unfold clampSize
  by_cases hc : lo ≤ capAt (some h) v
  · rw [if_pos hc]; exact capAt_le_some h v
  · rw [if_neg hc]; exact hlo

theorem clamp_mono (lo : Nat) (hi : Option Nat) {v w : Nat} (hvw : v ≤ w) :
    clampSize lo hi v ≤ clampSize lo hi w := by
  have hc := capAt_mono hi hvw
  unfold clampSize
  by_cases hw : lo ≤ capAt hi w
  · rw [if_pos hw]
    by_cases hv : lo ≤ capAt hi v
    · rw [if_pos hv]; exact hc
    · rw [if_neg hv]; exact hw
  · rw [if_neg hw, if_neg (fun hv => hw (Nat.le_trans hv hc))]
    exact Nat.le_refl lo

/-- Clamping raises a value only to the minimum. -/
theorem clamp_raise (lo : Nat) (hi : Option Nat) (v : Nat) (h : v < clampSize lo hi v) :
    clampSize lo hi v = lo := by
  revert h
  unfold clampSize
  by_cases hc : lo ≤ capAt hi v
  · rw [if_pos hc]
    intro h
    exact absurd (capAt_le hi v) (Nat.not_le_of_gt h)
  · rw [if_neg hc]; intro _; rfl

/-- Clamping lowers a value only to a maximum below it, which then also governs every larger
    value. -/
theorem clamp_lower (lo : Nat) (hi : Option Nat) {v w : Nat} (h : clampSize lo hi v < v)
    (hvw : v ≤ w) : clampSize lo hi w = clampSize lo hi v := by
  have hcap : capAt hi v < v := by
    revert h
    unfold clampSize
    by_cases hc : lo ≤ capAt hi v
    · rw [if_pos hc]; exact id
    · rw [if_neg hc]
      intro h
      exact Nat.lt_trans (Nat.lt_of_not_le hc) h
  have heq : capAt hi w = capAt hi v := by
    cases hi with
    | none => exact absurd hcap (Nat.lt_irrefl v)
    | some hh =>
        show (if w ≤ hh then w else hh) = (if v ≤ hh then v else hh)
        by_cases hv : v ≤ hh
        · have e : capAt (some hh) v = v := by
            show (if v ≤ hh then v else hh) = v
            rw [if_pos hv]
          rw [e] at hcap
          exact absurd hcap (Nat.lt_irrefl v)
        · have hw : ¬ w ≤ hh := fun hw => hv (Nat.le_trans hvw hw)
          rw [if_neg hv, if_neg hw]
  unfold clampSize
  rw [heq]

theorem clamp_zero (lo : Nat) (hi : Option Nat) : clampSize lo hi 0 = lo := by
  have h0 : capAt hi 0 = 0 := Nat.eq_zero_of_le_zero (capAt_le hi 0)
  unfold clampSize
  rw [h0]
  by_cases hl : lo ≤ 0
  · rw [if_pos hl]; exact (Nat.eq_zero_of_le_zero hl).symm
  · rw [if_neg hl]

theorem clamp_id {lo v : Nat} (h : lo ≤ v) : clampSize lo none v = v := by
  show (if lo ≤ v then v else lo) = v
  rw [if_pos h]

/-! ### The automatic minimum size (CSS Flexbox 4.5) -/

/-- The used value of `min-width: auto` (main axis) of a flex item: zero for a scroll
    container; otherwise the content size suggestion (`content`, the min-content main size),
    made no larger than the specified size suggestion (`spec`, a definite preferred main size)
    when there is one, and in all cases clamped by a definite maximum main size (`max`). -/
def autoMin (content : Nat) (spec max : Option Nat) (scroll : Bool) : Nat :=
  if scroll then 0 else capAt max (capAt spec content)

theorem autoMin_scroll (content : Nat) (spec max : Option Nat) :
    autoMin content spec max true = 0 := rfl

theorem autoMin_le_max (content : Nat) (spec : Option Nat) (h : Nat) (scroll : Bool) :
    autoMin content spec (some h) scroll ≤ h := by
  cases scroll with
  | true => exact Nat.zero_le h
  | false => exact capAt_le_some h _

theorem autoMin_le_content (content : Nat) (spec max : Option Nat) (scroll : Bool) :
    autoMin content spec max scroll ≤ content := by
  cases scroll with
  | true => exact Nat.zero_le _
  | false => exact Nat.le_trans (capAt_le max _) (capAt_le spec content)

theorem autoMin_le_spec (content : Nat) (s : Nat) (max : Option Nat) (scroll : Bool) :
    autoMin content (some s) max scroll ≤ s := by
  cases scroll with
  | true => exact Nat.zero_le _
  | false => exact Nat.le_trans (capAt_le max _) (capAt_le_some s content)

/-! ### Free space (CSS Flexbox 9.7 steps 1, 4 and 5b) -/

/-- `|a - b|`. -/
def absDiff (a b : Nat) : Nat := (a - b) + (b - a)

/-- A magnitude held in a kernel's `u32`: saturated at `freeCap`. -/
def satFree (x : Nat) : Nat := if x ≤ freeCap then x else freeCap

/-- The free space of a line whose items and fixed space use `used` of `cap`: whether it is
    positive (the grow factor is used), and its magnitude, saturated at `freeCap`. -/
def freeFields (cap used : Nat) : Bool × Nat :=
  (decide (used < cap), satFree (absDiff cap used))

theorem absDiff_of_le {a b : Nat} (h : b ≤ a) : absDiff a b = a - b := by
  unfold absDiff; rw [Arith.sub_eq_zero_of_le b a h, Nat.add_zero]

theorem absDiff_of_ge {a b : Nat} (h : a ≤ b) : absDiff a b = b - a := by
  unfold absDiff; rw [Arith.sub_eq_zero_of_le a b h, Nat.zero_add]

theorem satFree_le (x : Nat) : satFree x ≤ x := by
  unfold satFree
  by_cases h : x ≤ freeCap
  · rw [if_pos h]; exact Nat.le_refl x
  · rw [if_neg h]; exact Nat.le_of_lt (Nat.lt_of_not_le h)

theorem satFree_le_cap (x : Nat) : satFree x ≤ freeCap := by
  unfold satFree
  by_cases h : x ≤ freeCap
  · rw [if_pos h]; exact h
  · rw [if_neg h]; exact Nat.le_refl _

theorem satFree_of_le {x : Nat} (h : x ≤ freeCap) : satFree x = x := by
  unfold satFree; rw [if_pos h]

theorem free_grow_iff (cap used : Nat) : (freeFields cap used).1 = true ↔ used < cap :=
  ⟨of_decide_eq_true, decide_eq_true⟩

/-- CSS Flexbox 9.7 step 5b: when the unfrozen items' flex factors sum to less than one,
    only that fraction of the initial free space is distributed, if it is smaller. -/
def limitFree (rem initial fsum : Nat) : Nat :=
  if fsum < factorOne then
    (if initial * fsum / factorOne < rem then initial * fsum / factorOne else rem)
  else rem

theorem limitFree_le (rem initial fsum : Nat) : limitFree rem initial fsum ≤ rem := by
  unfold limitFree
  by_cases hf : fsum < factorOne
  · rw [if_pos hf]
    by_cases hv : initial * fsum / factorOne < rem
    · rw [if_pos hv]; exact Nat.le_of_lt hv
    · rw [if_neg hv]; exact Nat.le_refl rem
  · rw [if_neg hf]; exact Nat.le_refl rem

theorem limitFree_of_ge {rem initial fsum : Nat} (h : factorOne ≤ fsum) :
    limitFree rem initial fsum = rem := by
  unfold limitFree; rw [if_neg (Nat.not_lt_of_le h)]

/-! ### Distribution weights -/

/-- The weight an item's share of the free space is proportional to (CSS Flexbox 9.7 step
    5c): its flex grow factor; or, shrinking, its scaled flex shrink factor, the flex shrink
    factor times the inner flex base size (in units, rounded down). -/
def rawWeight (grow : Bool) (factor base : Nat) : Nat :=
  if grow then factor else factor * base / factorOne

/-- The common divisor that brings a weight total into a kernel's `u32`: one whenever the
    total already fits. -/
def divisorOf (total : Nat) : Nat :=
  if total ≤ freeCap then 1 else total / (freeCap + 1) + 1

/-- One weight divided by the divisor of the line's total (`ok` is false when the weight is
    not part of that total). -/
def reduceFields (w total : Nat) : Bool × Nat :=
  if w ≤ total then (true, w / divisorOf total) else (false, 0)

theorem divisor_pos (total : Nat) : 0 < divisorOf total := by
  unfold divisorOf
  by_cases h : total ≤ freeCap
  · rw [if_pos h]; decide
  · rw [if_neg h]; exact Nat.succ_pos _

theorem divisor_of_fits {total : Nat} (h : total ≤ freeCap) : divisorOf total = 1 := by
  unfold divisorOf; rw [if_pos h]

theorem reduce_total_fits (total : Nat) : total / divisorOf total ≤ freeCap := by
  unfold divisorOf
  by_cases h : total ≤ freeCap
  · rw [if_pos h, div_one']; exact h
  · rw [if_neg h]
    apply div_le_of_lt_mul (Nat.succ_pos _)
    have hl := lt_div_succ_mul total (freeCap + 1) (Nat.succ_pos _)
    rw [Nat.mul_comm]
    exact hl

theorem rawWeight_shrink_pos {factor base : Nat} (hf : factorOne ≤ factor) (hb : 0 < base) :
    0 < rawWeight false factor base := by
  show 0 < factor * base / factorOne
  apply le_div_of_mul_le (by decide)
  rw [Nat.one_mul]
  exact Nat.le_trans hf (Nat.le_trans (Nat.le_of_eq (Nat.mul_one factor).symm)
    (Nat.mul_le_mul_left factor hb))

/-! ### Shares: cumulative rounding -/

/-- The part of the free space `R` that the weights up to cumulative weight `P` (of a total
    `T`) receive: `R * P / T` rounded to the nearest unit, halves up. Zero when `T` is zero. -/
def pre (R P T : Nat) : Nat := if T = 0 then 0 else (R * P + T / 2) / T

/-- The share of the item whose weight `w` follows cumulative weight `P`: the difference of
    the rounded cumulative parts, so that consecutive shares add up exactly. -/
def shareOf (R P w T : Nat) : Nat := pre R (P + w) T - pre R P T

/-- The share kernel's fields: `ok` is false when `P + w` exceeds the total. -/
def shareFields (R P w T : Nat) : Bool × Nat :=
  if P + w ≤ T then (true, shareOf R P w T) else (false, 0)

theorem pre_bounds {T : Nat} (R P : Nat) (hT : 0 < T) :
    pre R P T * T ≤ R * P + T / 2 ∧ R * P + T / 2 < pre R P T * T + T := by
  unfold pre; rw [if_neg (Nat.ne_of_gt hT)]
  refine ⟨div_mul_le' _ T hT, ?_⟩
  have h := lt_div_succ_mul (R * P + T / 2) T hT
  rw [add_mul', Nat.one_mul] at h
  exact h

theorem pre_mono (R T : Nat) {P P' : Nat} (h : P ≤ P') : pre R P T ≤ pre R P' T := by
  unfold pre
  by_cases hT : T = 0
  · rw [if_pos hT, if_pos hT]; exact Nat.le_refl 0
  · rw [if_neg hT, if_neg hT]
    exact div_mono T (Nat.pos_of_ne_zero hT)
      (Nat.add_le_add_right (Nat.mul_le_mul_left R h) _)

theorem pre_full (R : Nat) {T : Nat} (hT : 0 < T) : pre R T T = R := by
  unfold pre; rw [if_neg (Nat.ne_of_gt hT)]
  apply div_unique hT (Nat.le_add_right _ _)
  rw [add_mul', Nat.one_mul]
  exact Nat.add_lt_add_left (half_lt T hT) _

theorem pre_zero (R T : Nat) : pre R 0 T = 0 := by
  unfold pre
  by_cases hT : T = 0
  · rw [if_pos hT]
  · rw [if_neg hT, Nat.mul_zero, Nat.zero_add]
    have hp := Nat.pos_of_ne_zero hT
    apply div_unique hp (by rw [Nat.zero_mul]; exact Nat.zero_le _)
    rw [Nat.zero_add, Nat.one_mul]
    exact half_lt T hp

theorem pre_le_of_le {R P T : Nat} (hT : 0 < T) (h : P ≤ T) : pre R P T ≤ R := by
  have := pre_mono R T h
  rw [pre_full R hT] at this
  exact this

theorem shareOf_zero (R P T : Nat) : shareOf R P 0 T = 0 := by
  unfold shareOf; rw [Nat.add_zero, Nat.sub_self]

theorem share_fields_ok {R P w T : Nat} (h : P + w ≤ T) :
    shareFields R P w T = (true, shareOf R P w T) := by
  unfold shareFields; rw [if_pos h]

theorem shareOf_add (R T : Nat) {P w : Nat} :
    shareOf R P w T + pre R P T = pre R (P + w) T :=
  Arith.sub_add_cancel _ _ (pre_mono R T (Nat.le_add_right P w))

/-- The rounding rule: each share is within one unit of the exact proportional share
    `R * w / T`, from either side. -/
theorem share_proportional {T : Nat} (R P w : Nat) (hT : 0 < T) :
    shareOf R P w T * T < R * w + T ∧ R * w < shareOf R P w T * T + T := by
  have hA := pre_bounds R (P + w) hT
  have hB := pre_bounds R P hT
  have hsum : shareOf R P w T * T + pre R P T * T = pre R (P + w) T * T := by
    rw [← add_mul', shareOf_add]
  rw [Nat.mul_add] at hA
  constructor
  · have h1 : shareOf R P w T * T + pre R P T * T ≤ R * w + (R * P + T / 2) := by
      rw [hsum, Nat.add_left_comm, ← Nat.add_assoc]
      exact hA.1
    have h2 : R * w + (R * P + T / 2) < R * w + (pre R P T * T + T) :=
      Nat.add_lt_add_left hB.2 _
    have h3 : R * w + (pre R P T * T + T) = R * w + T + pre R P T * T := by
      rw [Nat.add_comm (pre R P T * T) T, Nat.add_assoc]
    rw [h3] at h2
    exact Nat.lt_of_add_lt_add_right (Nat.lt_of_le_of_lt h1 h2)
  · have h1 : R * w + (R * P + T / 2) < shareOf R P w T * T + pre R P T * T + T := by
      rw [hsum, Nat.add_left_comm, ← Nat.add_assoc]
      exact hA.2
    have h2 : shareOf R P w T * T + pre R P T * T + T ≤
        shareOf R P w T * T + (R * P + T / 2) + T :=
      Nat.add_le_add_right (Nat.add_le_add_left hB.1 _) _
    have h3 : shareOf R P w T * T + (R * P + T / 2) + T =
        shareOf R P w T * T + T + (R * P + T / 2) := Nat.add_right_comm _ _ _
    rw [h3] at h2
    exact Nat.lt_of_add_lt_add_right (Nat.lt_of_lt_of_le h1 h2)

/-! ### Targets, violations, freezing -/

/-- CSS Flexbox 9.7 steps 5c and 5d for one unfrozen item with flex base size `base` and share
    `share`: the clamped target main size and its min and max violations. Growing, the
    unclamped target is `base + share`; shrinking it is `base - share`, which may be negative
    (the CSS text: "this may result in a negative inner main size; it will be corrected in the
    next step"), so its violations are measured against `base` exactly:
    `c + share + vmax = base + vmin` (`target_exact_shrink`). -/
def targetFields (grow : Bool) (base share lo : Nat) (hi : Option Nat) : Nat × Nat × Nat :=
  if grow then
    (clampSize lo hi (base + share), clampSize lo hi (base + share) - (base + share),
      (base + share) - clampSize lo hi (base + share))
  else
    (clampSize lo hi (base - share), (clampSize lo hi (base - share) + share) - base,
      base - (clampSize lo hi (base - share) + share))

theorem target_exact_grow (base share lo : Nat) (hi : Option Nat) :
    (targetFields true base share lo hi).1 + (targetFields true base share lo hi).2.2 =
      base + share + (targetFields true base share lo hi).2.1 :=
  absorb _ _

theorem target_exact_shrink (base share lo : Nat) (hi : Option Nat) :
    (targetFields false base share lo hi).1 + share + (targetFields false base share lo hi).2.2 =
      base + (targetFields false base share lo hi).2.1 :=
  absorb _ _

theorem target_one_sided (grow : Bool) (base share lo : Nat) (hi : Option Nat) :
    (targetFields grow base share lo hi).2.1 = 0 ∨ (targetFields grow base share lo hi).2.2 = 0 := by
  cases grow with
  | true => exact one_sided _ _
  | false => exact one_sided _ _

theorem target_ge_lo (grow : Bool) (base share lo : Nat) (hi : Option Nat) :
    lo ≤ (targetFields grow base share lo hi).1 := by
  cases grow with
  | true => exact clamp_ge_lo lo hi _
  | false => exact clamp_ge_lo lo hi _

/-- Shrinking by at least the flex base size: the negative unclamped target is floored at the
    min size, and the min violation records the whole overshoot, so the step 5e total sees it. -/
theorem target_shrink_overshoot {base share : Nat} (lo : Nat) (hi : Option Nat)
    (h : base ≤ share) : targetFields false base share lo hi = (lo, lo + share - base, 0) := by
  show (clampSize lo hi (base - share), (clampSize lo hi (base - share) + share) - base,
    base - (clampSize lo hi (base - share) + share)) = _
  rw [Arith.sub_eq_zero_of_le base share h, clamp_zero,
    Arith.sub_eq_zero_of_le base (lo + share) (Nat.le_trans h (Nat.le_add_left share lo))]

/-- CSS Flexbox 9.7 step 5e for one item, given the line's total min violation `smin` and max
    violation `smax`: zero total freezes every item, a positive total the items with a min
    violation, a negative total the items with a max violation. -/
def freezeRule (smin smax vmin vmax : Nat) : Bool :=
  if smin = smax then true else if smax < smin then decide (0 < vmin) else decide (0 < vmax)

theorem freeze_zero_total {smin smax : Nat} (vmin vmax : Nat) (h : smin = smax) :
    freezeRule smin smax vmin vmax = true := by
  unfold freezeRule; rw [if_pos h]

theorem freeze_positive_total {smin smax : Nat} (vmin vmax : Nat) (h : smax < smin) :
    freezeRule smin smax vmin vmax = decide (0 < vmin) := by
  unfold freezeRule; rw [if_neg (Nat.ne_of_gt h), if_pos h]

theorem freeze_negative_total {smin smax : Nat} (vmin vmax : Nat) (h : smin < smax) :
    freezeRule smin smax vmin vmax = decide (0 < vmax) := by
  unfold freezeRule; rw [if_neg (Nat.ne_of_lt h), if_neg (Nat.lt_asymm h)]

/-- CSS Flexbox 9.7 step 3: an item is inflexible, and frozen at its hypothetical main size,
    when its flex factor is zero, or when growing and its flex base size exceeds its
    hypothetical main size, or when shrinking and it is below it. -/
def inflexible (grow : Bool) (factor base hypo : Nat) : Bool :=
  if factor = 0 then true else if grow then decide (hypo < base) else decide (base < hypo)

/-! ### Pixel snapping -/

/-- Lengths are layout units of 1/64 px (Chromium `LayoutUnit`); a painted edge is the unit
    position rounded to the nearest pixel, halves up. -/
def pxSnap (u : Nat) : Nat := (u + 32) / 64

theorem pxSnap_bounds (u : Nat) : pxSnap u * 64 ≤ u + 32 ∧ u + 32 < pxSnap u * 64 + 64 := by
  refine ⟨div_mul_le' _ 64 (by decide), ?_⟩
  have h := lt_div_succ_mul (u + 32) 64 (by decide)
  rw [add_mul', Nat.one_mul] at h
  exact h

theorem pxSnap_mono {u v : Nat} (h : u ≤ v) : pxSnap u ≤ pxSnap v :=
  div_mono 64 (by decide) (Nat.add_le_add_right h 32)

/-! ### Sums over lists -/

/-- `Σ f` over a list. -/
def sumBy {α : Type} (f : α → Nat) : List α → Nat
  | [] => 0
  | a :: r => f a + sumBy f r

theorem sumBy_add {α : Type} (f g : α → Nat) :
    ∀ l : List α, sumBy (fun a => f a + g a) l = sumBy f l + sumBy g l
  | [] => rfl
  | a :: r => by
      show f a + g a + sumBy (fun a => f a + g a) r = f a + sumBy f r + (g a + sumBy g r)
      rw [sumBy_add f g r, Nat.add_assoc, Nat.add_left_comm (g a), ← Nat.add_assoc]

theorem sumBy_le_mem {α : Type} {f g : α → Nat} :
    ∀ {l : List α}, (∀ a, a ∈ l → f a ≤ g a) → sumBy f l ≤ sumBy g l
  | [], _ => Nat.le_refl 0
  | a :: r, h =>
      Nat.add_le_add (h a (List.Mem.head r))
        (sumBy_le_mem (fun b hb => h b (List.Mem.tail a hb)))

theorem sumBy_eq_mem {α : Type} {f g : α → Nat} :
    ∀ {l : List α}, (∀ a, a ∈ l → f a = g a) → sumBy f l = sumBy g l
  | [], _ => rfl
  | a :: r, h => by
      show f a + sumBy f r = g a + sumBy g r
      rw [h a (List.Mem.head r), sumBy_eq_mem (fun b hb => h b (List.Mem.tail a hb))]

theorem mem_le_sumBy {α : Type} (f : α → Nat) {a : α} :
    ∀ {l : List α}, a ∈ l → f a ≤ sumBy f l
  | b :: r, h => by
      cases h with
      | head _ => exact Nat.le_add_right _ _
      | tail _ hm => exact Nat.le_trans (mem_le_sumBy f hm) (Nat.le_add_left _ _)

theorem exists_pos_of_sumBy_pos {α : Type} (f : α → Nat) :
    ∀ {l : List α}, 0 < sumBy f l → ∃ a, a ∈ l ∧ 0 < f a
  | [], h => absurd h (Nat.lt_irrefl 0)
  | a :: r, h => by
      cases Nat.eq_zero_or_pos (f a) with
      | inl h0 =>
          have h' : 0 < sumBy f r := by
            have e : sumBy f (a :: r) = f a + sumBy f r := rfl
            rw [e, h0, Nat.zero_add] at h
            exact h
          match exists_pos_of_sumBy_pos f h' with
          | ⟨b, hb, hp⟩ => exact ⟨b, List.Mem.tail a hb, hp⟩
      | inr hp => exact ⟨a, List.Mem.head r, hp⟩

theorem sumBy_lt_mem {α : Type} {f g : α → Nat} :
    ∀ {l : List α}, (∀ a, a ∈ l → f a ≤ g a) → ∀ {b : α}, b ∈ l → f b < g b →
      sumBy f l < sumBy g l
  | a :: r, h, b, hb, hlt => by
      have hr : sumBy f r ≤ sumBy g r := sumBy_le_mem (fun c hc => h c (List.Mem.tail a hc))
      cases hb with
      | head _ => exact Nat.add_lt_add_of_lt_of_le hlt hr
      | tail _ hm =>
          exact Nat.add_lt_add_of_le_of_lt (h a (List.Mem.head r))
            (sumBy_lt_mem (fun c hc => h c (List.Mem.tail a hc)) hm hlt)

theorem sumBy_map {α β : Type} (f : β → Nat) (h : α → β) :
    ∀ l : List α, sumBy f (l.map h) = sumBy (fun a => f (h a)) l
  | [] => rfl
  | a :: r => by
      show f (h a) + sumBy f (r.map h) = f (h a) + sumBy (fun a => f (h a)) r
      rw [sumBy_map f h r]

theorem mem_map_of_mem {α β : Type} (h : α → β) {a : α} :
    ∀ {l : List α}, a ∈ l → h a ∈ l.map h
  | b :: r, hm => by
      cases hm with
      | head _ => exact List.Mem.head _
      | tail _ hm' => exact List.Mem.tail _ (mem_map_of_mem h hm')

theorem exists_of_mem_map {α β : Type} (h : α → β) {b : β} :
    ∀ {l : List α}, b ∈ l.map h → ∃ a, a ∈ l ∧ h a = b
  | a :: r, hm => by
      cases hm with
      | head _ => exact ⟨a, List.Mem.head r, rfl⟩
      | tail _ hm' =>
          match exists_of_mem_map h hm' with
          | ⟨c, hc, he⟩ => exact ⟨c, List.Mem.tail a hc, he⟩

theorem sumBy_div_le {α : Type} (f : α → Nat) (q : Nat) (hq : 0 < q) :
    ∀ l : List α, sumBy (fun a => f a / q) l ≤ sumBy f l / q
  | [] => Nat.zero_le _
  | _ :: r =>
      Nat.le_trans (Nat.add_le_add_left (sumBy_div_le f q hq r) _) (div_add_le _ _ q hq)

theorem eq_zero_of_sumBy_zero {α : Type} (f : α → Nat) {a : α} :
    ∀ {l : List α}, sumBy f l = 0 → a ∈ l → f a = 0
  | _, h, hm => Nat.eq_zero_of_le_zero (by rw [← h]; exact mem_le_sumBy f hm)

theorem one_ne_zero' : (1 : Nat) ≠ 0 := fun h => Nat.noConfusion h

theorem ne_true_of_eq_false {b : Bool} (h : b = false) : ¬ b = true :=
  fun h' => Bool.noConfusion (h.symm.trans h')

/-! ### One line (CSS Flexbox 9.7) -/

/-- A flex item of one line, in layout units: its flex base size, its used min and max main
    sizes (content box; `lo` is the resolved `min-*`, see `autoMin`), and its flex grow and
    flex shrink factors in millionths. -/
structure Item where
  base : Nat
  lo : Nat
  hi : Option Nat
  grow : Nat
  shrink : Nat

/-- The hypothetical main size: the flex base size clamped by the used min and max main
    sizes. -/
def Item.hypo (it : Item) : Nat := clampSize it.lo it.hi it.base

/-- The flex factor in use: the grow factor when the line grows, the shrink factor
    otherwise. -/
def Item.factor (g : Bool) (it : Item) : Nat := if g then it.grow else it.shrink

/-- An item during the loop of 9.7 step 5: frozen or not, and its target main size once
    frozen. -/
structure Slot where
  item : Item
  frozen : Bool
  target : Nat

namespace Slot

/-- The size an item takes in the free-space sums of 9.7 steps 4 and 5b: its target main size
    if frozen, otherwise its flex base size. -/
def size (s : Slot) : Nat := if s.frozen then s.target else s.item.base

/-- The size an item ends with: its target main size if frozen, otherwise its hypothetical
    main size. Once every item is frozen (`resolve_freezes_all`) it is the target. -/
def final (s : Slot) : Nat := if s.frozen then s.target else s.item.hypo

/-- The least size an item can still end with: its target if frozen, otherwise its used min
    main size. -/
def floor (s : Slot) : Nat := if s.frozen then s.target else s.item.lo

/-- One for an unfrozen item. -/
def unfrozen (s : Slot) : Nat := if s.frozen then 0 else 1

/-- The flex factor of an unfrozen item (step 5b sums these). -/
def factorU (g : Bool) (s : Slot) : Nat := if s.frozen then 0 else s.item.factor g

/-- The distribution weight of an unfrozen item, before reduction. -/
def rawU (g : Bool) (s : Slot) : Nat :=
  if s.frozen then 0 else rawWeight g (s.item.factor g) s.item.base

/-- The distribution weight of an unfrozen item, divided by the line's divisor `q`. -/
def weight (g : Bool) (q : Nat) (s : Slot) : Nat :=
  if s.frozen then 0 else rawWeight g (s.item.factor g) s.item.base / q

end Slot

/-- Each slot paired with its share of the free space `R`: shares are cumulative-rounded over
    the weights in line order, `P` being the weight before the slot. Frozen slots weigh zero,
    so their share is zero (`withShares_frozen`). -/
def withShares (g : Bool) (R T q : Nat) : Nat → List Slot → List (Slot × Nat)
  | _, [] => []
  | P, s :: r => (s, shareOf R P (s.weight g q) T) :: withShares g R T q (P + s.weight g q) r

/-- Target and violations of a slot given its share. -/
def evalT (g : Bool) (e : Slot × Nat) : Nat × Nat × Nat :=
  targetFields g e.1.item.base e.2 e.1.item.lo e.1.item.hi

def vminOf (g : Bool) (e : Slot × Nat) : Nat := if e.1.frozen then 0 else (evalT g e).2.1

def vmaxOf (g : Bool) (e : Slot × Nat) : Nat := if e.1.frozen then 0 else (evalT g e).2.2

/-- The share an unfrozen slot gains (growing). -/
def upOf (g : Bool) (e : Slot × Nat) : Nat := if e.1.frozen then 0 else if g then e.2 else 0

/-- The share an unfrozen slot loses (shrinking). -/
def dnOf (g : Bool) (e : Slot × Nat) : Nat := if e.1.frozen then 0 else if g then 0 else e.2

/-- 9.7 step 5e for one slot: an unfrozen slot that the rule freezes takes its clamped
    target. -/
def stepSlot (g : Bool) (smin smax : Nat) (e : Slot × Nat) : Slot :=
  if e.1.frozen then e.1
  else if freezeRule smin smax (vminOf g e) (vmaxOf g e) then ⟨e.1.item, true, (evalT g e).1⟩
  else e.1

/-- 9.7 step 5b: the remaining free space (magnitude), limited by the unfrozen flex factors
    when they sum to less than one. `R0` is the initial free space of step 4. -/
def roundFree (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) : Nat :=
  limitFree (freeFields cap (fixed + sumBy Slot.size ss)).2 R0 (sumBy (Slot.factorU g) ss)

/-- The divisor that brings this round's weight total into `u32` (one when it fits). -/
def divisorFor (g : Bool) (ss : List Slot) : Nat := divisorOf (sumBy (Slot.rawU g) ss)

/-- This round's (reduced) weight total. -/
def weightTotal (g : Bool) (ss : List Slot) : Nat := sumBy (Slot.weight g (divisorFor g ss)) ss

/-- 9.7 step 5c: every slot with its share of the remaining free space. -/
def roundShares (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) : List (Slot × Nat) :=
  withShares g (roundFree g cap fixed R0 ss) (weightTotal g ss) (divisorFor g ss) 0 ss

/-- 9.7 steps 5d and 5e: clamp, total the violations, freeze. -/
def roundStep (g : Bool) (es : List (Slot × Nat)) : List Slot :=
  es.map (stepSlot g (sumBy (vminOf g) es) (sumBy (vmaxOf g) es))

/-- One pass of the loop of 9.7 step 5. -/
def round (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) : List Slot :=
  roundStep g (roundShares g cap fixed R0 ss)

/-- The loop of 9.7 step 5 with `fuel` passes: it stops when every item is frozen, which
    `fuel` = the number of items guarantees (`resolve_freezes_all`). -/
def resolve (g : Bool) (cap fixed R0 : Nat) : Nat → List Slot → List Slot
  | 0, ss => ss
  | f + 1, ss =>
      if sumBy Slot.unfrozen ss = 0 then ss else resolve g cap fixed R0 f (round g cap fixed R0 ss)

/-- 9.7 steps 2 and 3: every item starts at its flex base size; inflexible items freeze at
    their hypothetical main size. -/
def initSlot (g : Bool) (it : Item) : Slot :=
  if inflexible g (it.factor g) it.base it.hypo then ⟨it, true, it.hypo⟩ else ⟨it, false, it.base⟩

/-- 9.7 step 1: the line grows when its items' hypothetical sizes and its fixed space are
    less than its room. -/
def growMode (cap fixed : Nat) (items : List Item) : Bool :=
  (freeFields cap (fixed + sumBy Item.hypo items)).1

/-- The slots after step 3. -/
def initSlots (cap fixed : Nat) (items : List Item) : List Slot :=
  items.map (initSlot (growMode cap fixed items))

/-- 9.7 step 4: the initial free space (magnitude), with frozen items at their target and the
    others at their flex base size. -/
def initialFree (cap fixed : Nat) (items : List Item) : Nat :=
  (freeFields cap (fixed + sumBy Slot.size (initSlots cap fixed items))).2

/-- The resolved line: one slot per item, in line order. -/
def resolveSlots (cap fixed : Nat) (items : List Item) : List Slot :=
  resolve (growMode cap fixed items) cap fixed (initialFree cap fixed items) items.length
    (initSlots cap fixed items)

/-- 9.7 step 6: the used main sizes of the line's items, in line order. -/
def resolveLine (cap fixed : Nat) (items : List Item) : List Nat :=
  (resolveSlots cap fixed items).map Slot.final

/-! ### The loop: bookkeeping -/

theorem withShares_fst (g : Bool) (R T q : Nat) :
    ∀ (P : Nat) (ss : List Slot), (withShares g R T q P ss).map Prod.fst = ss
  | _, [] => rfl
  | P, s :: r => by
      show s :: (withShares g R T q (P + s.weight g q) r).map Prod.fst = s :: r
      rw [withShares_fst g R T q _ r]

theorem withShares_mem (g : Bool) (R T q : Nat) :
    ∀ {P : Nat} {ss : List Slot} {e : Slot × Nat}, e ∈ withShares g R T q P ss →
      ∃ P', e.2 = shareOf R P' (e.1.weight g q) T
  | P, s :: r, e, hm => by
      cases hm with
      | head _ => exact ⟨P, rfl⟩
      | tail _ hm' => exact withShares_mem g R T q hm'

theorem withShares_frozen {g : Bool} {R T q P : Nat} {ss : List Slot} {e : Slot × Nat}
    (hm : e ∈ withShares g R T q P ss) (hf : e.1.frozen = true) : e.2 = 0 := by
  match withShares_mem g R T q hm with
  | ⟨P', h⟩ =>
      have hw : e.1.weight g q = 0 := by unfold Slot.weight; rw [if_pos hf]
      rw [h, hw, shareOf_zero]

theorem withShares_sum (g : Bool) (R T q : Nat) :
    ∀ (P : Nat) (ss : List Slot), sumBy Prod.snd (withShares g R T q P ss) + pre R P T =
      pre R (P + sumBy (Slot.weight g q) ss) T
  | P, [] => by show 0 + pre R P T = pre R (P + 0) T; rw [Nat.zero_add, Nat.add_zero]
  | P, s :: r => by
      show shareOf R P (s.weight g q) T + sumBy Prod.snd (withShares g R T q (P + s.weight g q) r)
          + pre R P T = pre R (P + (s.weight g q + sumBy (Slot.weight g q) r)) T
      rw [Nat.add_right_comm, shareOf_add, Nat.add_comm, withShares_sum g R T q _ r,
        Nat.add_assoc]

theorem sumBy_fst {f : Slot → Nat} {es : List (Slot × Nat)} {ss : List Slot}
    (h : es.map Prod.fst = ss) : sumBy (fun e => f e.1) es = sumBy f ss := by
  rw [← h, sumBy_map]

theorem roundShares_fst (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    (roundShares g cap fixed R0 ss).map Prod.fst = ss :=
  withShares_fst _ _ _ _ _ _

theorem roundShares_sum (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy Prod.snd (roundShares g cap fixed R0 ss) =
      pre (roundFree g cap fixed R0 ss) (weightTotal g ss) (weightTotal g ss) := by
  have h := withShares_sum g (roundFree g cap fixed R0 ss) (weightTotal g ss) (divisorFor g ss)
    0 ss
  rw [pre_zero, Nat.add_zero, Nat.zero_add] at h
  exact h

theorem roundShares_sum_le (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy Prod.snd (roundShares g cap fixed R0 ss) ≤ roundFree g cap fixed R0 ss := by
  rw [roundShares_sum]
  cases Nat.eq_zero_or_pos (weightTotal g ss) with
  | inl h0 => rw [h0]; unfold pre; rw [if_pos rfl]; exact Nat.zero_le _
  | inr hp => rw [pre_full _ hp]; exact Nat.le_refl _

theorem roundShares_sum_eq {g : Bool} {cap fixed R0 : Nat} {ss : List Slot}
    (hT : 0 < weightTotal g ss) :
    sumBy Prod.snd (roundShares g cap fixed R0 ss) = roundFree g cap fixed R0 ss := by
  rw [roundShares_sum, pre_full _ hT]

theorem up_dn_sum (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy (upOf g) (roundShares g cap fixed R0 ss) + sumBy (dnOf g) (roundShares g cap fixed R0 ss)
      = sumBy Prod.snd (roundShares g cap fixed R0 ss) := by
  rw [← sumBy_add]
  apply sumBy_eq_mem
  intro e he
  unfold upOf dnOf
  cases hf : e.1.frozen with
  | true =>
      rw [if_pos rfl, if_pos rfl]
      exact (withShares_frozen he hf).symm
  | false =>
      rw [if_neg Bool.false_ne_true, if_neg Bool.false_ne_true]
      cases g with
      | true => rfl
      | false => exact Nat.zero_add _

theorem step_frozen {g : Bool} {a b : Nat} {e : Slot × Nat} (hf : e.1.frozen = true) :
    stepSlot g a b e = e.1 := by
  unfold stepSlot; rw [if_pos hf]

theorem step_freeze {g : Bool} {a b : Nat} {e : Slot × Nat} (hf : e.1.frozen = false)
    (hz : freezeRule a b (vminOf g e) (vmaxOf g e) = true) :
    stepSlot g a b e = ⟨e.1.item, true, (evalT g e).1⟩ := by
  unfold stepSlot; rw [if_neg (ne_true_of_eq_false hf), if_pos hz]

theorem step_keep {g : Bool} {a b : Nat} {e : Slot × Nat} (hf : e.1.frozen = false)
    (hz : freezeRule a b (vminOf g e) (vmaxOf g e) = false) : stepSlot g a b e = e.1 := by
  unfold stepSlot; rw [if_neg (ne_true_of_eq_false hf), if_neg (ne_true_of_eq_false hz)]

theorem step_item (g : Bool) (a b : Nat) (e : Slot × Nat) : (stepSlot g a b e).item = e.1.item := by
  unfold stepSlot
  by_cases hf : e.1.frozen = true
  · rw [if_pos hf]
  · rw [if_neg hf]
    by_cases hz : freezeRule a b (vminOf g e) (vmaxOf g e) = true
    · rw [if_pos hz]
    · rw [if_neg hz]

/-- The accounting identity of one unfrozen slot: its clamped target, plus what it lost and
    its max violation, equals its flex base size plus what it gained and its min violation. -/
theorem slot_exact (g : Bool) {e : Slot × Nat} (hf : e.1.frozen = false) :
    (evalT g e).1 + dnOf g e + vmaxOf g e = e.1.item.base + upOf g e + vminOf g e := by
  unfold dnOf upOf vminOf vmaxOf
  rw [if_neg (ne_true_of_eq_false hf), if_neg (ne_true_of_eq_false hf),
    if_neg (ne_true_of_eq_false hf), if_neg (ne_true_of_eq_false hf)]
  cases g with
  | true =>
      show (evalT true e).1 + 0 + (evalT true e).2.2 = e.1.item.base + e.2 + (evalT true e).2.1
      rw [Nat.add_zero]
      exact target_exact_grow _ _ _ _
  | false =>
      show (evalT false e).1 + e.2 + (evalT false e).2.2 = e.1.item.base + 0 + (evalT false e).2.1
      rw [Nat.add_zero]
      exact target_exact_shrink _ _ _ _

/-! ### The loop: one slot -/

theorem lt_of_sub_pos' {a b : Nat} (h : 0 < a - b) : b < a :=
  Nat.lt_of_not_le (fun hab => by rw [Arith.sub_eq_zero_of_le a b hab] at h; exact Nat.lt_irrefl 0 h)

theorem sub_pos_of_lt' {a b : Nat} (h : b < a) : 0 < a - b := by
  have e := Arith.sub_add_cancel a b (Nat.le_of_lt h)
  cases Nat.eq_zero_or_pos (a - b) with
  | inl h0 => rw [h0, Nat.zero_add] at e; rw [e] at h; exact absurd h (Nat.lt_irrefl _)
  | inr hp => exact hp

theorem Slot.final_frozen {s : Slot} (h : s.frozen = true) : s.final = s.target := by
  unfold Slot.final; rw [if_pos h]

theorem Slot.size_frozen {s : Slot} (h : s.frozen = true) : s.size = s.target := by
  unfold Slot.size; rw [if_pos h]

theorem Slot.floor_frozen {s : Slot} (h : s.frozen = true) : s.floor = s.target := by
  unfold Slot.floor; rw [if_pos h]

theorem Slot.final_open {s : Slot} (h : s.frozen = false) : s.final = s.item.hypo := by
  unfold Slot.final; rw [if_neg (ne_true_of_eq_false h)]

theorem Slot.size_open {s : Slot} (h : s.frozen = false) : s.size = s.item.base := by
  unfold Slot.size; rw [if_neg (ne_true_of_eq_false h)]

theorem Slot.floor_open {s : Slot} (h : s.frozen = false) : s.floor = s.item.lo := by
  unfold Slot.floor; rw [if_neg (ne_true_of_eq_false h)]

theorem vmin_frozen {g : Bool} {e : Slot × Nat} (h : e.1.frozen = true) : vminOf g e = 0 := by
  unfold vminOf; rw [if_pos h]

theorem vmax_frozen {g : Bool} {e : Slot × Nat} (h : e.1.frozen = true) : vmaxOf g e = 0 := by
  unfold vmaxOf; rw [if_pos h]

theorem up_frozen {g : Bool} {e : Slot × Nat} (h : e.1.frozen = true) : upOf g e = 0 := by
  unfold upOf; rw [if_pos h]

theorem dn_frozen {g : Bool} {e : Slot × Nat} (h : e.1.frozen = true) : dnOf g e = 0 := by
  unfold dnOf; rw [if_pos h]

theorem vmin_open {g : Bool} {e : Slot × Nat} (h : e.1.frozen = false) :
    vminOf g e = (evalT g e).2.1 := by
  unfold vminOf; rw [if_neg (ne_true_of_eq_false h)]

theorem vmax_open {g : Bool} {e : Slot × Nat} (h : e.1.frozen = false) :
    vmaxOf g e = (evalT g e).2.2 := by
  unfold vmaxOf; rw [if_neg (ne_true_of_eq_false h)]

theorem up_grow {e : Slot × Nat} (h : e.1.frozen = false) : upOf true e = e.2 := by
  unfold upOf; rw [if_neg (ne_true_of_eq_false h)]; rfl

theorem dn_grow (e : Slot × Nat) : dnOf true e = 0 := by
  unfold dnOf
  by_cases h : e.1.frozen = true
  · rw [if_pos h]
  · rw [if_neg h]; rfl

theorem up_shrink (e : Slot × Nat) : upOf false e = 0 := by
  unfold upOf
  by_cases h : e.1.frozen = true
  · rw [if_pos h]
  · rw [if_neg h]; rfl

theorem dn_shrink {e : Slot × Nat} (h : e.1.frozen = false) : dnOf false e = e.2 := by
  unfold dnOf; rw [if_neg (ne_true_of_eq_false h)]; rfl

theorem step_frozen_cases {g : Bool} {a b : Nat} {e : Slot × Nat} (h : e.1.frozen = false) :
    (freezeRule a b (vminOf g e) (vmaxOf g e) = true ∧
      stepSlot g a b e = ⟨e.1.item, true, (evalT g e).1⟩) ∨
    (freezeRule a b (vminOf g e) (vmaxOf g e) = false ∧ stepSlot g a b e = e.1) := by
  cases hz : freezeRule a b (vminOf g e) (vmaxOf g e) with
  | true => exact Or.inl ⟨rfl, step_freeze h hz⟩
  | false => exact Or.inr ⟨rfl, step_keep h hz⟩

/-- A slot frozen after the round satisfies the accounting identity with its new target. -/
theorem pt_after_frozen (g : Bool) (a b : Nat) (e : Slot × Nat)
    (h : (stepSlot g a b e).frozen = true) :
    (stepSlot g a b e).target + dnOf g e + vmaxOf g e = e.1.size + upOf g e + vminOf g e := by
  cases hf : e.1.frozen with
  | true =>
      rw [step_frozen hf, Slot.size_frozen hf, dn_frozen hf, vmax_frozen hf, up_frozen hf,
        vmin_frozen hf]
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := g) hf with
      | inl hz =>
          rw [hz.2, Slot.size_open hf]
          exact slot_exact g hf
      | inr hz =>
          rw [hz.2] at h
          rw [hf] at h
          exact Bool.noConfusion h

/-- Growing: the target an unfrozen slot reaches is at least its hypothetical size. -/
theorem grow_target_ge (e : Slot × Nat) :
    e.1.item.hypo ≤ (evalT true e).1 :=
  clamp_mono _ _ (Nat.le_add_right _ _)

/-- Shrinking: the target an unfrozen slot reaches is at most its hypothetical size. -/
theorem shrink_target_le (e : Slot × Nat) : (evalT false e).1 ≤ e.1.item.hypo :=
  clamp_mono _ _ (Nat.sub_le _ _)

/-- Growing, a min violation clamps to the used min main size, which is the hypothetical
    size. -/
theorem grow_min_violation {e : Slot × Nat} (h : 0 < (evalT true e).2.1) :
    (evalT true e).1 = e.1.item.lo :=
  clamp_raise _ _ _ (lt_of_sub_pos' h)

/-- Shrinking, a min violation clamps to the used min main size. -/
theorem shrink_min_violation {e : Slot × Nat} (h : 0 < (evalT false e).2.1) :
    (evalT false e).1 = e.1.item.lo := by
  have hlt : e.1.item.base < (evalT false e).1 + e.2 := lt_of_sub_pos' h
  cases Nat.le_total e.2 e.1.item.base with
  | inl hle =>
      apply clamp_raise
      apply Nat.lt_of_add_lt_add_right (n := e.2)
      rw [Arith.sub_add_cancel _ _ hle]
      exact hlt
  | inr hge =>
      have h0 : e.1.item.base - e.2 = 0 := Arith.sub_eq_zero_of_le _ _ hge
      show clampSize e.1.item.lo e.1.item.hi (e.1.item.base - e.2) = e.1.item.lo
      rw [h0]
      exact clamp_zero _ _

/-- Shrinking, a max violation clamps to the hypothetical size. -/
theorem shrink_max_violation {e : Slot × Nat} (h : 0 < (evalT false e).2.2) :
    (evalT false e).1 = e.1.item.hypo := by
  have hlt : (evalT false e).1 + e.2 < e.1.item.base := lt_of_sub_pos' h
  have hle : e.2 ≤ e.1.item.base :=
    Nat.le_trans (Nat.le_add_left _ _) (Nat.le_of_lt hlt)
  have hc : (evalT false e).1 < e.1.item.base - e.2 := by
    apply Nat.lt_of_add_lt_add_right (n := e.2)
    rw [Arith.sub_add_cancel _ _ hle]
    exact hlt
  exact (clamp_lower _ _ hc (Nat.sub_le _ _)).symm

/-! ### The loop: one round -/

theorem add3_shuffle (a b c x y z : Nat) : a + x + (b + y) + (c + z) = a + b + c + (x + y + z) := by
  rw [Nat.add_assoc a x, Nat.add_left_comm x b y, ← Nat.add_assoc a b, Nat.add_assoc (a + b),
    Nat.add_assoc (a + b), Nat.add_left_comm (x + y) c z, ← Nat.add_assoc (a + b) c,
    Nat.add_assoc x y z]

theorem sumBy_le3 {α : Type} {f g h f' g' h' : α → Nat} :
    ∀ {l : List α}, (∀ a, a ∈ l → f a + g a + h a ≤ f' a + g' a + h' a) →
      sumBy f l + sumBy g l + sumBy h l ≤ sumBy f' l + sumBy g' l + sumBy h' l
  | [], _ => Nat.le_refl 0
  | a :: r, hp => by
      show f a + sumBy f r + (g a + sumBy g r) + (h a + sumBy h r) ≤
        f' a + sumBy f' r + (g' a + sumBy g' r) + (h' a + sumBy h' r)
      rw [add3_shuffle, add3_shuffle]
      exact Nat.add_le_add (hp a (List.Mem.head r))
        (sumBy_le3 (fun b hb => hp b (List.Mem.tail a hb)))

theorem sumBy_eq3 {α : Type} {f g h f' g' h' : α → Nat} {l : List α}
    (hp : ∀ a, a ∈ l → f a + g a + h a = f' a + g' a + h' a) :
    sumBy f l + sumBy g l + sumBy h l = sumBy f' l + sumBy g' l + sumBy h' l :=
  Nat.le_antisymm (sumBy_le3 (fun a ha => Nat.le_of_eq (hp a ha)))
    (sumBy_le3 (fun a ha => Nat.le_of_eq (hp a ha).symm))

theorem mem_roundShares {g : Bool} {cap fixed R0 : Nat} {ss : List Slot} {e : Slot × Nat}
    (he : e ∈ roundShares g cap fixed R0 ss) : e.1 ∈ ss := by
  have h := mem_map_of_mem Prod.fst he
  rw [roundShares_fst] at h
  exact h

theorem roundFree_le_abs (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    roundFree g cap fixed R0 ss ≤ absDiff cap (fixed + sumBy Slot.size ss) :=
  Nat.le_trans (limitFree_le _ _ _) (satFree_le _)

theorem room_grow {cap X R : Nat} (hX : X ≤ cap) (hR : R ≤ absDiff cap X) : X + R ≤ cap := by
  rw [absDiff_of_le hX] at hR
  have h := Nat.add_le_add_left hR X
  rw [Nat.add_comm X (cap - X), Arith.sub_add_cancel cap X hX] at h
  exact h

theorem room_shrink {cap X R : Nat} (hX : cap ≤ X) (hR : R ≤ absDiff cap X) : cap + R ≤ X := by
  rw [absDiff_of_ge hX] at hR
  have h := Nat.add_le_add_left hR cap
  rw [Nat.add_comm cap (X - cap), Arith.sub_add_cancel X cap hX] at h
  exact h

theorem up_le_free (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy (upOf g) (roundShares g cap fixed R0 ss) ≤ roundFree g cap fixed R0 ss :=
  Nat.le_trans (Nat.le_trans (Nat.le_add_right _ _) (Nat.le_of_eq (up_dn_sum g cap fixed R0 ss)))
    (roundShares_sum_le _ _ _ _ _)

theorem dn_le_free (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy (dnOf g) (roundShares g cap fixed R0 ss) ≤ roundFree g cap fixed R0 ss :=
  Nat.le_trans (Nat.le_trans (Nat.le_add_left _ _) (Nat.le_of_eq (up_dn_sum g cap fixed R0 ss)))
    (roundShares_sum_le _ _ _ _ _)

/-- Growing: the new final size, plus the slot's max violation, is at most its old size plus
    its gain and its min violation. -/
theorem grow_pt (a b : Nat) (e : Slot × Nat) :
    (stepSlot true a b e).final + dnOf true e + vmaxOf true e ≤
      e.1.size + upOf true e + vminOf true e := by
  cases hf : e.1.frozen with
  | true =>
      rw [step_frozen hf, Slot.size_frozen hf, Slot.final_frozen hf, dn_frozen hf,
        vmax_frozen hf, up_frozen hf, vmin_frozen hf]
      exact Nat.le_refl _
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := true) hf with
      | inl hz =>
          have h := pt_after_frozen true a b e (by rw [hz.2])
          rw [Slot.final_frozen (by rw [hz.2])]
          exact Nat.le_of_eq h
      | inr hz =>
          rw [hz.2, Slot.final_open hf, Slot.size_open hf, ← slot_exact true hf]
          exact Nat.add_le_add_right (Nat.add_le_add_right (grow_target_ge e) _) _

/-- Growing with a positive total violation: no final size increases. -/
theorem grow_pt_pos {a b : Nat} (hlt : b < a) (e : Slot × Nat) :
    (stepSlot true a b e).final ≤ e.1.final := by
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf]; exact Nat.le_refl _
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := true) hf with
      | inl hz =>
          rw [hz.2, Slot.final_open hf]
          have hv : 0 < vminOf true e := by
            have h1 := hz.1
            rw [freeze_positive_total _ _ hlt] at h1
            exact of_decide_eq_true h1
          rw [vmin_open hf] at hv
          show (evalT true e).1 ≤ e.1.item.hypo
          rw [grow_min_violation hv]
          exact clamp_ge_lo _ _ _
      | inr hz => rw [hz.2]; exact Nat.le_refl _

/-- Shrinking: the old size, plus the slot's min violation, is at most its new final size plus
    its loss and its max violation. -/
theorem shrink_pt (a b : Nat) (e : Slot × Nat) :
    e.1.size + upOf false e + vminOf false e ≤
      (stepSlot false a b e).final + dnOf false e + vmaxOf false e := by
  cases hf : e.1.frozen with
  | true =>
      rw [step_frozen hf, Slot.size_frozen hf, Slot.final_frozen hf, dn_frozen hf,
        vmax_frozen hf, up_frozen hf, vmin_frozen hf]
      exact Nat.le_refl _
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := false) hf with
      | inl hz =>
          have h := pt_after_frozen false a b e (by rw [hz.2])
          rw [Slot.final_frozen (by rw [hz.2])]
          exact Nat.le_of_eq h.symm
      | inr hz =>
          rw [hz.2, Slot.final_open hf, Slot.size_open hf, ← slot_exact false hf]
          exact Nat.add_le_add_right (Nat.add_le_add_right (shrink_target_le e) _) _

/-- Shrinking with a negative total violation: no final size changes. -/
theorem shrink_pt_neg {a b : Nat} (hlt : a < b) (e : Slot × Nat) :
    (stepSlot false a b e).final = e.1.final := by
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf]
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := false) hf with
      | inl hz =>
          rw [hz.2, Slot.final_open hf]
          have hv : 0 < vmaxOf false e := by
            have h1 := hz.1
            rw [freeze_negative_total _ _ hlt] at h1
            exact of_decide_eq_true h1
          rw [vmax_open hf] at hv
          exact shrink_max_violation hv
      | inr hz => rw [hz.2]

/-- Shrinking: the new floor, plus loss and max violation, is at most the old size plus the
    min violation. -/
theorem floor_pt (a b : Nat) (e : Slot × Nat) :
    (stepSlot false a b e).floor + dnOf false e + vmaxOf false e ≤
      e.1.size + upOf false e + vminOf false e := by
  cases hf : e.1.frozen with
  | true =>
      rw [step_frozen hf, Slot.size_frozen hf, Slot.floor_frozen hf, dn_frozen hf,
        vmax_frozen hf, up_frozen hf, vmin_frozen hf]
      exact Nat.le_refl _
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := false) hf with
      | inl hz =>
          have h := pt_after_frozen false a b e (by rw [hz.2])
          rw [Slot.floor_frozen (by rw [hz.2])]
          exact Nat.le_of_eq h
      | inr hz =>
          rw [hz.2, Slot.floor_open hf, Slot.size_open hf, ← slot_exact false hf]
          exact Nat.add_le_add_right (Nat.add_le_add_right (target_ge_lo _ _ _ _ _) _) _

/-- Shrinking with a positive total violation: no floor changes. -/
theorem floor_pt_pos {a b : Nat} (hlt : b < a) (e : Slot × Nat) :
    (stepSlot false a b e).floor = e.1.floor := by
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf]
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := false) hf with
      | inl hz =>
          rw [hz.2, Slot.floor_open hf]
          have hv : 0 < vminOf false e := by
            have h1 := hz.1
            rw [freeze_positive_total _ _ hlt] at h1
            exact of_decide_eq_true h1
          rw [vmin_open hf] at hv
          exact shrink_min_violation hv
      | inr hz => rw [hz.2]

theorem round_sum (f : Slot → Nat) (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy f (round g cap fixed R0 ss) =
      sumBy (fun e => f (stepSlot g (sumBy (vminOf g) (roundShares g cap fixed R0 ss))
        (sumBy (vmaxOf g) (roundShares g cap fixed R0 ss)) e)) (roundShares g cap fixed R0 ss) :=
  sumBy_map _ _ _

theorem used_le_final_grow {ss : List Slot}
    (hshape : ∀ s, s ∈ ss → s.frozen = false → s.item.base ≤ s.item.hypo) :
    sumBy Slot.size ss ≤ sumBy Slot.final ss :=
  sumBy_le_mem (fun s hs => by
    cases hf : s.frozen with
    | true => rw [Slot.size_frozen hf, Slot.final_frozen hf]; exact Nat.le_refl _
    | false => rw [Slot.size_open hf, Slot.final_open hf]; exact hshape s hs hf)

theorem final_le_used_shrink {ss : List Slot}
    (hshape : ∀ s, s ∈ ss → s.frozen = false → s.item.hypo ≤ s.item.base) :
    sumBy Slot.final ss ≤ sumBy Slot.size ss :=
  sumBy_le_mem (fun s hs => by
    cases hf : s.frozen with
    | true => rw [Slot.size_frozen hf, Slot.final_frozen hf]; exact Nat.le_refl _
    | false => rw [Slot.size_open hf, Slot.final_open hf]; exact hshape s hs hf)

/-- One round of a growing line never takes the line past its room. -/
theorem round_grow_bound {cap fixed R0 : Nat} {ss : List Slot}
    (hshape : ∀ s, s ∈ ss → s.frozen = false → s.item.base ≤ s.item.hypo)
    (hb : fixed + sumBy Slot.final ss ≤ cap) :
    fixed + sumBy Slot.final (round true cap fixed R0 ss) ≤ cap := by
  have hroom : fixed + sumBy Slot.size ss + roundFree true cap fixed R0 ss ≤ cap :=
    room_grow (Nat.le_trans (Nat.add_le_add_left (used_le_final_grow hshape) fixed) hb)
      (roundFree_le_abs _ _ _ _ _)
  have hup := up_le_free true cap fixed R0 ss
  have hsz : sumBy (fun e => e.1.size) (roundShares true cap fixed R0 ss) = sumBy Slot.size ss :=
    sumBy_fst (roundShares_fst _ _ _ _ _)
  have hfin : sumBy (fun e => e.1.final) (roundShares true cap fixed R0 ss) =
      sumBy Slot.final ss := sumBy_fst (roundShares_fst _ _ _ _ _)
  rw [round_sum]
  generalize roundShares true cap fixed R0 ss = es at hup hsz hfin
  cases Nat.lt_or_ge (sumBy (vmaxOf true) es) (sumBy (vminOf true) es) with
  | inl hlt =>
      have h := sumBy_le_mem (l := es) (fun e _ => grow_pt_pos hlt e)
      rw [hfin] at h
      exact Nat.le_trans (Nat.add_le_add_left h fixed) hb
  | inr hge =>
      have h := sumBy_le3 (l := es) (fun e _ =>
        grow_pt (sumBy (vminOf true) es) (sumBy (vmaxOf true) es) e)
      rw [hsz] at h
      have h2 : sumBy (fun e => (stepSlot true (sumBy (vminOf true) es)
            (sumBy (vmaxOf true) es) e).final) es + sumBy (vmaxOf true) es ≤
          sumBy Slot.size ss + sumBy (upOf true) es + sumBy (vmaxOf true) es :=
        Nat.le_trans (Nat.add_le_add_right (Nat.le_add_right _ _) _)
          (Nat.le_trans h (Nat.add_le_add_left hge _))
      have h3 := Arith.le_of_add_le_add_right _ h2
      have h4 := Nat.add_le_add_left (Nat.le_trans h3 (Nat.add_le_add_left hup _)) fixed
      rw [← Nat.add_assoc] at h4
      exact Nat.le_trans h4 hroom

/-- One round of a shrinking line never leaves the line short of its room. -/
theorem round_shrink_bound {cap fixed R0 : Nat} {ss : List Slot}
    (hshape : ∀ s, s ∈ ss → s.frozen = false → s.item.hypo ≤ s.item.base)
    (hb : cap ≤ fixed + sumBy Slot.final ss) :
    cap ≤ fixed + sumBy Slot.final (round false cap fixed R0 ss) := by
  have hroom : cap + roundFree false cap fixed R0 ss ≤ fixed + sumBy Slot.size ss :=
    room_shrink (Nat.le_trans hb (Nat.add_le_add_left (final_le_used_shrink hshape) fixed))
      (roundFree_le_abs _ _ _ _ _)
  have hdn := dn_le_free false cap fixed R0 ss
  have hsz : sumBy (fun e => e.1.size) (roundShares false cap fixed R0 ss) = sumBy Slot.size ss :=
    sumBy_fst (roundShares_fst _ _ _ _ _)
  have hfin : sumBy (fun e => e.1.final) (roundShares false cap fixed R0 ss) =
      sumBy Slot.final ss := sumBy_fst (roundShares_fst _ _ _ _ _)
  rw [round_sum]
  generalize roundShares false cap fixed R0 ss = es at hdn hsz hfin
  cases Nat.lt_or_ge (sumBy (vminOf false) es) (sumBy (vmaxOf false) es) with
  | inl hlt =>
      have h := sumBy_eq_mem (l := es) (fun e _ => shrink_pt_neg hlt e)
      rw [hfin] at h
      rw [h]
      exact hb
  | inr hge =>
      have h := sumBy_le3 (l := es) (fun e _ =>
        shrink_pt (sumBy (vminOf false) es) (sumBy (vmaxOf false) es) e)
      rw [hsz] at h
      have h2 : sumBy Slot.size ss + sumBy (vmaxOf false) es ≤
          sumBy (fun e => (stepSlot false (sumBy (vminOf false) es)
            (sumBy (vmaxOf false) es) e).final) es + sumBy (dnOf false) es +
            sumBy (vmaxOf false) es :=
        Nat.le_trans (Nat.add_le_add (Nat.le_add_right _ _) hge) h
      have h3 := Arith.le_of_add_le_add_right _ h2
      have h4 : cap + roundFree false cap fixed R0 ss ≤
          fixed + sumBy (fun e => (stepSlot false (sumBy (vminOf false) es)
            (sumBy (vmaxOf false) es) e).final) es + roundFree false cap fixed R0 ss := by
        refine Nat.le_trans hroom ?_
        rw [Nat.add_assoc]
        exact Nat.add_le_add_left (Nat.le_trans h3 (Nat.add_le_add_left hdn _)) fixed
      exact Arith.le_of_add_le_add_right _ h4

/-! ### The loop: what a round keeps -/

theorem sumBy_zero {α : Type} : ∀ l : List α, sumBy (fun _ => 0) l = 0
  | [] => rfl
  | _ :: r => by show 0 + sumBy (fun _ => 0) r = 0; rw [sumBy_zero r]

theorem mem_round {g : Bool} {cap fixed R0 : Nat} {ss : List Slot} {s' : Slot}
    (h : s' ∈ round g cap fixed R0 ss) :
    ∃ e, e ∈ roundShares g cap fixed R0 ss ∧
      s' = stepSlot g (sumBy (vminOf g) (roundShares g cap fixed R0 ss))
        (sumBy (vmaxOf g) (roundShares g cap fixed R0 ss)) e :=
  match exists_of_mem_map _ h with
  | ⟨e, he, hs⟩ => ⟨e, he, hs.symm⟩

/-- A slot after a round is a slot before it, frozen or not, or a slot it froze at its
    clamped target. -/
theorem round_slot {g : Bool} {cap fixed R0 : Nat} {ss : List Slot} {s' : Slot}
    (h : s' ∈ round g cap fixed R0 ss) :
    s' ∈ ss ∨ ∃ e, e ∈ roundShares g cap fixed R0 ss ∧ e.1.frozen = false ∧
      s' = ⟨e.1.item, true, (evalT g e).1⟩ := by
  match mem_round h with
  | ⟨e, he, hs⟩ =>
      cases hf : e.1.frozen with
      | true => rw [hs, step_frozen hf]; exact Or.inl (mem_roundShares he)
      | false =>
          cases step_frozen_cases (a := sumBy (vminOf g) (roundShares g cap fixed R0 ss))
              (b := sumBy (vmaxOf g) (roundShares g cap fixed R0 ss)) (g := g) hf with
          | inl hz => rw [hs, hz.2]; exact Or.inr ⟨e, he, hf, rfl⟩
          | inr hz => rw [hs, hz.2]; exact Or.inl (mem_roundShares he)

/-- An unfrozen slot after a round was unfrozen, unchanged, before it. -/
theorem round_open {g : Bool} {cap fixed R0 : Nat} {ss : List Slot} {s' : Slot}
    (h : s' ∈ round g cap fixed R0 ss) (hf : s'.frozen = false) : s' ∈ ss := by
  cases round_slot h with
  | inl hs => exact hs
  | inr hx =>
      match hx with
      | ⟨_, _, _, hs⟩ => rw [hs] at hf; exact Bool.noConfusion hf

theorem round_sum_item (f : Item → Nat) (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    sumBy (fun s => f s.item) (round g cap fixed R0 ss) = sumBy (fun s => f s.item) ss := by
  rw [round_sum]
  have h : ∀ e, e ∈ roundShares g cap fixed R0 ss →
      (fun e => f (stepSlot g (sumBy (vminOf g) (roundShares g cap fixed R0 ss))
        (sumBy (vmaxOf g) (roundShares g cap fixed R0 ss)) e).item) e = (fun e => f e.1.item) e :=
    fun e _ => by show f (stepSlot _ _ _ e).item = f e.1.item; rw [step_item]
  rw [sumBy_eq_mem h]
  exact sumBy_fst (f := fun s => f s.item) (roundShares_fst _ _ _ _ _)

theorem map_item_round (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    (round g cap fixed R0 ss).map Slot.item = ss.map Slot.item := by
  have h2 : ∀ (es : List (Slot × Nat)) (a b : Nat),
      (es.map (stepSlot g a b)).map Slot.item = (es.map Prod.fst).map Slot.item := by
    intro es a b
    induction es with
    | nil => rfl
    | cons e r ih =>
        show (stepSlot g a b e).item :: (r.map (stepSlot g a b)).map Slot.item =
          e.1.item :: (r.map Prod.fst).map Slot.item
        rw [step_item, ih]
  show ((roundShares g cap fixed R0 ss).map _).map Slot.item = _
  rw [h2, roundShares_fst]

/-- A round only freezes: the number of unfrozen slots never grows, and it falls by at least
    one while some slot is unfrozen (every branch of step 5e freezes at least one item). -/
theorem round_progress (g : Bool) (cap fixed R0 : Nat) (ss : List Slot)
    (h : sumBy Slot.unfrozen ss ≠ 0) :
    sumBy Slot.unfrozen (round g cap fixed R0 ss) < sumBy Slot.unfrozen ss := by
  have hu : sumBy (fun e => e.1.unfrozen) (roundShares g cap fixed R0 ss) =
      sumBy Slot.unfrozen ss := sumBy_fst (roundShares_fst _ _ _ _ _)
  rw [round_sum, ← hu]
  generalize hes : roundShares g cap fixed R0 ss = es at hu
  have hle : ∀ e, e ∈ es → (stepSlot g (sumBy (vminOf g) es) (sumBy (vmaxOf g) es) e).unfrozen ≤
      e.1.unfrozen := by
    intro e _
    cases hf : e.1.frozen with
    | true => rw [step_frozen hf]; exact Nat.le_refl _
    | false =>
        cases step_frozen_cases (a := sumBy (vminOf g) es) (b := sumBy (vmaxOf g) es) (g := g)
            hf with
        | inl hz => rw [hz.2]; exact Nat.zero_le _
        | inr hz => rw [hz.2]; exact Nat.le_refl _
  have hfreeze : ∀ e, e ∈ es → e.1.frozen = false →
      freezeRule (sumBy (vminOf g) es) (sumBy (vmaxOf g) es) (vminOf g e) (vmaxOf g e) = true →
      (stepSlot g (sumBy (vminOf g) es) (sumBy (vmaxOf g) es) e).unfrozen < e.1.unfrozen := by
    intro e _ hf hz
    rw [step_freeze hf hz]
    unfold Slot.unfrozen
    rw [if_neg (ne_true_of_eq_false hf)]
    exact Nat.lt_succ_self 0
  have hpos : 0 < sumBy (fun e => e.1.unfrozen) es := by rw [hu]; exact Nat.pos_of_ne_zero h
  cases Nat.lt_trichotomy (sumBy (vminOf g) es) (sumBy (vmaxOf g) es) with
  | inl hlt =>
      match exists_pos_of_sumBy_pos _ (Nat.lt_of_le_of_lt (Nat.zero_le _) hlt) with
      | ⟨e, he, hv⟩ =>
          cases hf : e.1.frozen with
          | true => rw [vmax_frozen hf] at hv; exact absurd hv (Nat.lt_irrefl 0)
          | false =>
              apply sumBy_lt_mem hle he
              apply hfreeze e he hf
              rw [freeze_negative_total _ _ hlt]
              exact decide_eq_true hv
  | inr hge =>
      cases hge with
      | inl heq =>
          match exists_pos_of_sumBy_pos _ hpos with
          | ⟨e, he, hv⟩ =>
              cases hf : e.1.frozen with
              | true =>
                  unfold Slot.unfrozen at hv; rw [if_pos hf] at hv
                  exact absurd hv (Nat.lt_irrefl 0)
              | false => exact sumBy_lt_mem hle he (hfreeze e he hf (freeze_zero_total _ _ heq))
      | inr hlt =>
          match exists_pos_of_sumBy_pos _ (Nat.lt_of_le_of_lt (Nat.zero_le _) hlt) with
          | ⟨e, he, hv⟩ =>
              cases hf : e.1.frozen with
              | true => rw [vmin_frozen hf] at hv; exact absurd hv (Nat.lt_irrefl 0)
              | false =>
                  apply sumBy_lt_mem hle he
                  apply hfreeze e he hf
                  rw [freeze_positive_total _ _ hlt]
                  exact decide_eq_true hv

/-! ### The loop: running it -/

theorem resolve_done (g : Bool) (cap fixed R0 : Nat) :
    ∀ (n : Nat) (ss : List Slot), sumBy Slot.unfrozen ss = 0 → resolve g cap fixed R0 n ss = ss
  | 0, _, _ => rfl
  | _ + 1, ss, h => by
      show (if sumBy Slot.unfrozen ss = 0 then ss else _) = ss
      rw [if_pos h]

theorem resolve_induct (g : Bool) (cap fixed R0 : Nat) (P : List Slot → Prop)
    (hstep : ∀ ss, P ss → sumBy Slot.unfrozen ss ≠ 0 → P (round g cap fixed R0 ss)) :
    ∀ (n : Nat) (ss : List Slot), P ss → P (resolve g cap fixed R0 n ss)
  | 0, _, h => h
  | n + 1, ss, h => by
      show P (if sumBy Slot.unfrozen ss = 0 then ss else resolve g cap fixed R0 n
        (round g cap fixed R0 ss))
      by_cases h0 : sumBy Slot.unfrozen ss = 0
      · rw [if_pos h0]; exact h
      · rw [if_neg h0]; exact resolve_induct g cap fixed R0 P hstep n _ (hstep ss h h0)

/-- The loop ends with every item frozen when it may run once per unfrozen item. -/
theorem resolve_freezes (g : Bool) (cap fixed R0 : Nat) :
    ∀ (n : Nat) (ss : List Slot), sumBy Slot.unfrozen ss ≤ n →
      sumBy Slot.unfrozen (resolve g cap fixed R0 n ss) = 0
  | 0, _, h => Nat.eq_zero_of_le_zero h
  | n + 1, ss, h => by
      by_cases h0 : sumBy Slot.unfrozen ss = 0
      · rw [resolve_done g cap fixed R0 _ ss h0]; exact h0
      · show sumBy Slot.unfrozen (if sumBy Slot.unfrozen ss = 0 then ss else
          resolve g cap fixed R0 n (round g cap fixed R0 ss)) = 0
        rw [if_neg h0]
        apply resolve_freezes g cap fixed R0 n
        exact Nat.le_of_lt_succ (Nat.lt_of_lt_of_le (round_progress g cap fixed R0 ss h0) h)

theorem unfrozen_le_one (s : Slot) : s.unfrozen ≤ 1 := by
  unfold Slot.unfrozen
  by_cases h : s.frozen = true
  · rw [if_pos h]; exact Nat.zero_le 1
  · rw [if_neg h]; exact Nat.le_refl 1

theorem sumBy_le_length {α : Type} (f : α → Nat) (h : ∀ a, f a ≤ 1) :
    ∀ l : List α, sumBy f l ≤ l.length
  | [] => Nat.le_refl 0
  | a :: r => by
      show f a + sumBy f r ≤ r.length + 1
      rw [Nat.add_comm]
      exact Nat.add_le_add (sumBy_le_length f h r) (h a)

theorem sumBy_initSlots (f : Slot → Nat) (cap fixed : Nat) (items : List Item) :
    sumBy f (initSlots cap fixed items) =
      sumBy (fun it => f (initSlot (growMode cap fixed items) it)) items :=
  sumBy_map _ _ _

theorem map_item_initSlots (cap fixed : Nat) (items : List Item) :
    (initSlots cap fixed items).map Slot.item = items := by
  have h : ∀ (g : Bool) (l : List Item), (l.map (initSlot g)).map Slot.item = l := by
    intro g l
    induction l with
    | nil => rfl
    | cons it r ih =>
        show (initSlot g it).item :: (r.map (initSlot g)).map Slot.item = it :: r
        rw [ih]
        have hi : (initSlot g it).item = it := by
          unfold initSlot
          by_cases hx : inflexible g (it.factor g) it.base it.hypo = true
          · rw [if_pos hx]
          · rw [if_neg hx]
        rw [hi]
  exact h _ items

/-- Every item is frozen when the loop ends (9.7 step 5a): it runs at most once per item. -/
theorem resolve_freezes_all (cap fixed : Nat) (items : List Item) :
    sumBy Slot.unfrozen (resolveSlots cap fixed items) = 0 := by
  apply resolve_freezes
  have hl : ∀ l : List Slot, (l.map Slot.item).length = l.length := by
    intro l
    induction l with
    | nil => rfl
    | cons _ r ih => show (r.map Slot.item).length + 1 = r.length + 1; rw [ih]
  have h1 := sumBy_le_length _ unfrozen_le_one (initSlots cap fixed items)
  have h2 : (initSlots cap fixed items).length = items.length := by
    rw [← hl, map_item_initSlots]
  rw [h2] at h1
  exact h1

/-- One used main size per item, in line order. -/
theorem resolveSlots_items (cap fixed : Nat) (items : List Item) :
    (resolveSlots cap fixed items).map Slot.item = items := by
  have h := resolve_induct (growMode cap fixed items) cap fixed (initialFree cap fixed items)
    (fun ss => ss.map Slot.item = items)
    (fun ss hss _ => by show (round _ _ _ _ ss).map Slot.item = items; rw [map_item_round]; exact hss)
    items.length (initSlots cap fixed items) (map_item_initSlots cap fixed items)
  exact h

/-! ### The loop: the start (9.7 steps 1 to 4) -/

theorem growMode_iff (cap fixed : Nat) (items : List Item) :
    growMode cap fixed items = true ↔ fixed + sumBy Item.hypo items < cap :=
  free_grow_iff _ _

theorem inflexible_false {g : Bool} {f b h : Nat} (hx : inflexible g f b h = false) :
    f ≠ 0 ∧ (g = true → b ≤ h) ∧ (g = false → h ≤ b) := by
  unfold inflexible at hx
  by_cases hf : f = 0
  · rw [if_pos hf] at hx; exact Bool.noConfusion hx
  · rw [if_neg hf] at hx
    refine ⟨hf, ?_, ?_⟩
    · intro hg
      rw [hg] at hx
      exact Nat.le_of_not_lt (of_decide_eq_false hx)
    · intro hg
      rw [hg] at hx
      exact Nat.le_of_not_lt (of_decide_eq_false hx)

theorem initSlot_cases (g : Bool) (it : Item) :
    (inflexible g (it.factor g) it.base it.hypo = true ∧ initSlot g it = ⟨it, true, it.hypo⟩) ∨
    (inflexible g (it.factor g) it.base it.hypo = false ∧ initSlot g it = ⟨it, false, it.base⟩) := by
  cases hx : inflexible g (it.factor g) it.base it.hypo with
  | true => left; refine ⟨rfl, ?_⟩; unfold initSlot; rw [if_pos hx]
  | false => right; refine ⟨rfl, ?_⟩; unfold initSlot; rw [if_neg (ne_true_of_eq_false hx)]

theorem initSlot_final (g : Bool) (it : Item) : (initSlot g it).final = it.hypo := by
  cases initSlot_cases g it with
  | inl h => rw [h.2]; rfl
  | inr h => rw [h.2]; rfl

theorem initSlot_open {g : Bool} {it : Item} (h : (initSlot g it).frozen = false) :
    it.factor g ≠ 0 ∧ (g = true → it.base ≤ it.hypo) ∧ (g = false → it.hypo ≤ it.base) := by
  cases initSlot_cases g it with
  | inl hx => rw [hx.2] at h; exact Bool.noConfusion h
  | inr hx => exact inflexible_false hx.1

theorem mem_initSlots {cap fixed : Nat} {items : List Item} {s : Slot}
    (h : s ∈ initSlots cap fixed items) :
    ∃ it, it ∈ items ∧ s = initSlot (growMode cap fixed items) it :=
  match exists_of_mem_map _ h with
  | ⟨it, hit, he⟩ => ⟨it, hit, he.symm⟩

theorem init_open {cap fixed : Nat} {items : List Item} {s : Slot}
    (hs : s ∈ initSlots cap fixed items) (hf : s.frozen = false) :
    s.item ∈ items ∧ s.item.factor (growMode cap fixed items) ≠ 0 ∧
      (growMode cap fixed items = true → s.item.base ≤ s.item.hypo) ∧
      (growMode cap fixed items = false → s.item.hypo ≤ s.item.base) := by
  match mem_initSlots hs with
  | ⟨it, hit, he⟩ =>
      rw [he] at hf ⊢
      have hi : (initSlot (growMode cap fixed items) it).item = it := by
        cases initSlot_cases (growMode cap fixed items) it with
        | inl hx => rw [hx.2]
        | inr hx => rw [hx.2]
      rw [hi]
      exact ⟨hit, initSlot_open hf⟩

theorem init_final_sum (cap fixed : Nat) (items : List Item) :
    sumBy Slot.final (initSlots cap fixed items) = sumBy Item.hypo items := by
  rw [sumBy_initSlots]
  exact sumBy_eq_mem (fun it _ => initSlot_final _ it)

/-! ### What the loop ends with -/

/-- Every frozen target is a clamped value, so it lies within the used min and max sizes. -/
theorem round_final_clamped {g : Bool} {cap fixed R0 : Nat} {ss : List Slot}
    (h : ∀ s, s ∈ ss → ∃ v, s.final = clampSize s.item.lo s.item.hi v) :
    ∀ s, s ∈ round g cap fixed R0 ss → ∃ v, s.final = clampSize s.item.lo s.item.hi v := by
  intro s' hs'
  cases round_slot hs' with
  | inl hs => exact h s' hs
  | inr hx =>
      match hx with
      | ⟨e, _, _, he⟩ =>
          rw [he]
          cases g with
          | true => exact ⟨e.1.item.base + e.2, rfl⟩
          | false => exact ⟨e.1.item.base - e.2, rfl⟩

/-- No item ends below its used min main size (so never below zero), and none ends above a
    max main size that is not below its min size (CSS 2.1 10.4: the min wins when they
    cross). -/
theorem flex_min_max_respected (cap fixed : Nat) (items : List Item) :
    ∀ s, s ∈ resolveSlots cap fixed items →
      s.item.lo ≤ s.final ∧ ∀ h, s.item.hi = some h → s.item.lo ≤ h → s.final ≤ h := by
  have hinv := resolve_induct (growMode cap fixed items) cap fixed (initialFree cap fixed items)
    (fun ss => ∀ s, s ∈ ss → ∃ v, s.final = clampSize s.item.lo s.item.hi v)
    (fun _ hss _ => round_final_clamped hss) items.length (initSlots cap fixed items)
    (fun s hs => match mem_initSlots hs with
      | ⟨it, _, he⟩ => by
          rw [he, initSlot_final]
          have hi : (initSlot (growMode cap fixed items) it).item = it := by
            cases initSlot_cases (growMode cap fixed items) it with
            | inl hx => rw [hx.2]
            | inr hx => rw [hx.2]
          rw [hi]
          exact ⟨it.base, rfl⟩)
  intro s hs
  match hinv s hs with
  | ⟨v, hv⟩ =>
      rw [hv]
      refine ⟨clamp_ge_lo _ _ _, ?_⟩
      intro h hh hlo
      rw [hh]
      exact clamp_le_hi _ _ _ hlo

/-- The used main sizes: once the loop ends every item is frozen, so the final size is the
    target main size of step 6. -/
theorem final_is_target (cap fixed : Nat) (items : List Item) :
    ∀ s, s ∈ resolveSlots cap fixed items → s.frozen = true ∧ s.final = s.target := by
  intro s hs
  have h0 := eq_zero_of_sumBy_zero Slot.unfrozen (resolve_freezes_all cap fixed items) hs
  cases hf : s.frozen with
  | true => exact ⟨rfl, Slot.final_frozen hf⟩
  | false =>
      unfold Slot.unfrozen at h0
      rw [if_neg (ne_true_of_eq_false hf)] at h0
      exact absurd h0 one_ne_zero'

theorem resolveLine_sum (cap fixed : Nat) (items : List Item) :
    sumBy id (resolveLine cap fixed items) = sumBy Slot.final (resolveSlots cap fixed items) :=
  sumBy_map _ _ _

/-- A growing line never grows past its room: positive free space is never over-distributed. -/
theorem flex_grow_never_exceeds_free_space (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = true) :
    fixed + sumBy id (resolveLine cap fixed items) ≤ cap := by
  rw [resolveLine_sum]
  have hinv := resolve_induct true cap fixed (initialFree cap fixed items)
    (fun ss => (∀ s, s ∈ ss → s.frozen = false → s.item.base ≤ s.item.hypo) ∧
      fixed + sumBy Slot.final ss ≤ cap)
    (fun ss hss _ => ⟨fun s hs hf => hss.1 s (round_open hs hf) hf,
      round_grow_bound hss.1 hss.2⟩)
    items.length (initSlots cap fixed items)
    ⟨fun s hs hf => (init_open hs hf).2.2.1 hg,
      by rw [init_final_sum]; exact Nat.le_of_lt ((growMode_iff _ _ _).mp hg)⟩
  unfold resolveSlots
  rw [hg]
  exact hinv.2

/-- A shrinking line never shrinks below its room: negative free space is never
    over-distributed. -/
theorem flex_shrink_never_exceeds_free_space (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = false) :
    cap ≤ fixed + sumBy id (resolveLine cap fixed items) := by
  rw [resolveLine_sum]
  have hmode : cap ≤ fixed + sumBy Item.hypo items :=
    Nat.le_of_not_lt (fun h => by rw [(growMode_iff _ _ _).mpr h] at hg; exact Bool.noConfusion hg)
  have hinv := resolve_induct false cap fixed (initialFree cap fixed items)
    (fun ss => (∀ s, s ∈ ss → s.frozen = false → s.item.hypo ≤ s.item.base) ∧
      cap ≤ fixed + sumBy Slot.final ss)
    (fun ss hss _ => ⟨fun s hs hf => hss.1 s (round_open hs hf) hf,
      round_shrink_bound hss.1 hss.2⟩)
    items.length (initSlots cap fixed items)
    ⟨fun s hs hf => (init_open hs hf).2.2.2 hg, by rw [init_final_sum]; exact hmode⟩
  unfold resolveSlots
  rw [hg]
  exact hinv.2

/-! ### Exact fill -/

theorem roundFree_exact {g : Bool} {cap fixed R0 : Nat} {ss : List Slot}
    (hf : factorOne ≤ sumBy (Slot.factorU g) ss)
    (ha : absDiff cap (fixed + sumBy Slot.size ss) ≤ freeCap) :
    roundFree g cap fixed R0 ss = absDiff cap (fixed + sumBy Slot.size ss) := by
  show limitFree (satFree (absDiff cap (fixed + sumBy Slot.size ss))) R0 _ = _
  rw [limitFree_of_ge hf, satFree_of_le ha]

theorem sumBy_up_shrink (es : List (Slot × Nat)) : sumBy (upOf false) es = 0 := by
  have h := sumBy_eq_mem (l := es) (g := fun _ => 0) (fun e _ => up_shrink e)
  rw [h]
  exact sumBy_zero es

theorem sumBy_dn_grow (es : List (Slot × Nat)) : sumBy (dnOf true) es = 0 := by
  have h := sumBy_eq_mem (l := es) (g := fun _ => 0) (fun e _ => dn_grow e)
  rw [h]
  exact sumBy_zero es

theorem exists_open {ss : List Slot} (h : sumBy Slot.unfrozen ss ≠ 0) :
    ∃ s, s ∈ ss ∧ s.frozen = false :=
  match exists_pos_of_sumBy_pos _ (Nat.pos_of_ne_zero h) with
  | ⟨s, hs, hp⟩ => by
      cases hf : s.frozen with
      | true =>
          unfold Slot.unfrozen at hp; rw [if_pos hf] at hp
          exact absurd hp (Nat.lt_irrefl 0)
      | false => exact ⟨s, hs, hf⟩

theorem factor_sum_ge {g : Bool} {ss : List Slot} {s : Slot} (hs : s ∈ ss)
    (hf : s.frozen = false) (hD : factorOne ≤ s.item.factor g) :
    factorOne ≤ sumBy (Slot.factorU g) ss := by
  have h := mem_le_sumBy (Slot.factorU g) hs
  unfold Slot.factorU at h
  rw [if_neg (ne_true_of_eq_false hf)] at h
  exact Nat.le_trans hD h

theorem divisorFor_one {g : Bool} {ss : List Slot}
    (h : sumBy (Slot.rawU g) ss ≤ freeCap) : divisorFor g ss = 1 :=
  divisor_of_fits h

theorem rawU_le (g : Bool) (s : Slot) :
    s.rawU g ≤ rawWeight g (s.item.factor g) s.item.base := by
  unfold Slot.rawU
  by_cases hf : s.frozen = true
  · rw [if_pos hf]; exact Nat.zero_le _
  · rw [if_neg hf]; exact Nat.le_refl _

theorem weight_one {g : Bool} {s : Slot} (hf : s.frozen = false) :
    s.weight g 1 = rawWeight g (s.item.factor g) s.item.base := by
  unfold Slot.weight; rw [if_neg (ne_true_of_eq_false hf), div_one']

theorem clamp_ge_none (lo v : Nat) : v ≤ clampSize lo none v := by
  show v ≤ (if lo ≤ v then v else lo)
  by_cases h : lo ≤ v
  · rw [if_pos h]; exact Nat.le_refl v
  · rw [if_neg h]; exact Nat.le_of_lt (Nat.lt_of_not_le h)

theorem round_shrink_floor {cap fixed R0 : Nat} {ss : List Slot}
    (hfloor : fixed + sumBy Slot.floor ss ≤ cap)
    (hexact : cap + sumBy (dnOf false) (roundShares false cap fixed R0 ss) =
      fixed + sumBy Slot.size ss) :
    fixed + sumBy Slot.floor (round false cap fixed R0 ss) ≤ cap := by
  have hsz := sumBy_fst (f := Slot.size) (roundShares_fst false cap fixed R0 ss)
  have hfl := sumBy_fst (f := Slot.floor) (roundShares_fst false cap fixed R0 ss)
  have hup := sumBy_up_shrink (roundShares false cap fixed R0 ss)
  rw [round_sum]
  generalize roundShares false cap fixed R0 ss = es at hexact hsz hfl hup
  cases Nat.lt_or_ge (sumBy (vmaxOf false) es) (sumBy (vminOf false) es) with
  | inl hlt =>
      have h := sumBy_eq_mem (l := es) (fun e _ => floor_pt_pos hlt e)
      rw [hfl] at h
      rw [h]
      exact hfloor
  | inr hge =>
      have h := sumBy_le3 (l := es) (fun e _ =>
        floor_pt (sumBy (vminOf false) es) (sumBy (vmaxOf false) es) e)
      rw [hsz, hup, Nat.add_zero] at h
      have h3 := Arith.le_of_add_le_add_right _ (Nat.le_trans h (Nat.add_le_add_left hge _))
      have h4 : fixed + sumBy (fun e => (stepSlot false (sumBy (vminOf false) es)
            (sumBy (vmaxOf false) es) e).floor) es + sumBy (dnOf false) es ≤
          cap + sumBy (dnOf false) es := by
        rw [Nat.add_assoc, hexact]
        exact Nat.add_le_add_left h3 fixed
      exact Arith.le_of_add_le_add_right _ h4

theorem round_grow_fill {cap fixed R0 : Nat} {ss : List Slot}
    (hshape : ∀ s, s ∈ ss → s.frozen = false → s.item.base ≤ s.item.hypo)
    (hnohi : ∀ s, s ∈ ss → s.frozen = false → s.item.hi = none)
    (hb : fixed + sumBy Slot.final ss ≤ cap)
    (hexact : fixed + sumBy Slot.size ss +
      sumBy (upOf true) (roundShares true cap fixed R0 ss) = cap)
    (hall : sumBy Slot.unfrozen (round true cap fixed R0 ss) = 0) :
    fixed + sumBy Slot.final (round true cap fixed R0 ss) = cap := by
  have hbound := round_grow_bound (R0 := R0) hshape hb
  have hfz : ∀ e, e ∈ roundShares true cap fixed R0 ss →
      (stepSlot true (sumBy (vminOf true) (roundShares true cap fixed R0 ss))
        (sumBy (vmaxOf true) (roundShares true cap fixed R0 ss)) e).frozen = true := by
    intro e he
    have h0 := eq_zero_of_sumBy_zero Slot.unfrozen hall (mem_map_of_mem _ he)
    unfold Slot.unfrozen at h0
    by_cases hf : (stepSlot true (sumBy (vminOf true) (roundShares true cap fixed R0 ss))
        (sumBy (vmaxOf true) (roundShares true cap fixed R0 ss)) e).frozen = true
    · exact hf
    · rw [if_neg hf] at h0; exact absurd h0 one_ne_zero'
  have hvmax : ∀ e, e ∈ roundShares true cap fixed R0 ss → vmaxOf true e = 0 := by
    intro e he
    cases hf : e.1.frozen with
    | true => exact vmax_frozen hf
    | false =>
        rw [vmax_open hf]
        show e.1.item.base + e.2 - clampSize e.1.item.lo e.1.item.hi (e.1.item.base + e.2) = 0
        rw [hnohi e.1 (mem_roundShares he) hf]
        exact Arith.sub_eq_zero_of_le _ _ (clamp_ge_none _ _)
  have hsz := sumBy_fst (f := Slot.size) (roundShares_fst true cap fixed R0 ss)
  have hdn := sumBy_dn_grow (roundShares true cap fixed R0 ss)
  rw [round_sum] at hbound ⊢
  generalize roundShares true cap fixed R0 ss = es at hexact hfz hvmax hsz hdn hbound
  have hvm : sumBy (vmaxOf true) es = 0 := by
    rw [sumBy_eq_mem (g := fun _ => 0) hvmax]; exact sumBy_zero es
  have heq := sumBy_eq3 (l := es)
    (f := fun e => (stepSlot true (sumBy (vminOf true) es) (sumBy (vmaxOf true) es) e).final)
    (g := dnOf true) (h := vmaxOf true) (f' := fun e => e.1.size) (g' := upOf true)
    (h' := vminOf true) (fun e he => by
      show (stepSlot true (sumBy (vminOf true) es) (sumBy (vmaxOf true) es) e).final +
          dnOf true e + vmaxOf true e = e.1.size + upOf true e + vminOf true e
      rw [Slot.final_frozen (hfz e he)]
      exact pt_after_frozen true _ _ e (hfz e he))
  rw [hdn, Nat.add_zero, hsz] at heq
  generalize sumBy (fun e => (stepSlot true (sumBy (vminOf true) es)
    (sumBy (vmaxOf true) es) e).final) es = A at heq hbound ⊢
  rw [hvm, Nat.add_zero] at heq
  apply Nat.le_antisymm hbound
  rw [heq, ← Nat.add_assoc, ← Nat.add_assoc, hexact]
  exact Nat.le_add_right _ _

/-- A growing line fills its room exactly when it can: some item grows, every growing item
    has a flex grow factor of at least one and no max main size, the grow factors total at
    most `freeCap` millionths and the room fits `freeCap` units. Rounding never leaves a unit
    undistributed (`roundShares_sum_eq`). -/
theorem flex_grow_fills (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = true)
    (hitems : ∀ it, it ∈ items → it.grow = 0 ∨ (factorOne ≤ it.grow ∧ it.hi = none))
    (hsome : ∃ it, it ∈ items ∧ it.grow ≠ 0)
    (hsum : sumBy Item.grow items ≤ freeCap)
    (hcap : cap ≤ fixed + freeCap) :
    fixed + sumBy id (resolveLine cap fixed items) = cap := by
  rw [resolveLine_sum]
  let P : List Slot → Prop := fun ss =>
    (∀ s, s ∈ ss → s.frozen = false → s.item.base ≤ s.item.hypo) ∧
    (∀ s, s ∈ ss → s.frozen = false → factorOne ≤ s.item.grow ∧ s.item.hi = none) ∧
    fixed + sumBy Slot.final ss ≤ cap ∧
    sumBy (fun s => s.item.grow) ss ≤ freeCap ∧
    (sumBy Slot.unfrozen ss = 0 → fixed + sumBy Slot.final ss = cap)
  have hstep : ∀ ss, P ss → sumBy Slot.unfrozen ss ≠ 0 →
      P (round true cap fixed (initialFree cap fixed items) ss) := by
    intro ss hss h0
    match hss with
    | ⟨hshape, hflex, hb, hgs, _⟩ =>
    match exists_open h0 with
    | ⟨s0, hs0, hf0⟩ =>
    have hfs : factorOne ≤ sumBy (Slot.factorU true) ss :=
      factor_sum_ge hs0 hf0 (hflex s0 hs0 hf0).1
    have hX : fixed + sumBy Slot.size ss ≤ cap :=
      Nat.le_trans (Nat.add_le_add_left (used_le_final_grow hshape) fixed) hb
    have habs : absDiff cap (fixed + sumBy Slot.size ss) ≤ freeCap := by
      rw [absDiff_of_le hX]
      apply Arith.sub_le_of_le_add
      refine Nat.le_trans hcap ?_
      rw [Nat.add_comm fixed freeCap]
      exact Nat.add_le_add_left (Nat.le_add_right fixed _) _
    have hR := roundFree_exact (R0 := initialFree cap fixed items) hfs habs
    have hraw : sumBy (Slot.rawU true) ss ≤ freeCap :=
      Nat.le_trans (sumBy_le_mem (fun s _ => rawU_le true s)) hgs
    have hT : 0 < weightTotal true ss := by
      unfold weightTotal
      rw [divisorFor_one hraw]
      have hw := mem_le_sumBy (Slot.weight true 1) hs0
      rw [weight_one hf0] at hw
      exact Nat.lt_of_lt_of_le (Nat.lt_of_lt_of_le (by decide) (hflex s0 hs0 hf0).1) hw
    have hup : sumBy (upOf true) (roundShares true cap fixed (initialFree cap fixed items) ss) =
        roundFree true cap fixed (initialFree cap fixed items) ss := by
      have h1 := up_dn_sum true cap fixed (initialFree cap fixed items) ss
      rw [sumBy_dn_grow, Nat.add_zero, roundShares_sum_eq hT] at h1
      exact h1
    have hexact : fixed + sumBy Slot.size ss +
        sumBy (upOf true) (roundShares true cap fixed (initialFree cap fixed items) ss) = cap := by
      rw [hup, hR, absDiff_of_le hX, Nat.add_comm]
      exact Arith.sub_add_cancel _ _ hX
    exact ⟨fun s hs hf => hshape s (round_open hs hf) hf,
      fun s hs hf => hflex s (round_open hs hf) hf,
      round_grow_bound hshape hb,
      by rw [round_sum_item (fun it => it.grow)]; exact hgs,
      round_grow_fill hshape (fun s hs hf => (hflex s hs hf).2) hb hexact⟩
  have hinit : P (initSlots cap fixed items) := by
    refine ⟨fun s hs hf => (init_open hs hf).2.2.1 hg, ?_, ?_, ?_, ?_⟩
    · intro s hs hf
      have ho := init_open hs hf
      have hne : s.item.grow ≠ 0 := by
        have h := ho.2.1
        rw [hg] at h
        exact h
      cases hitems s.item ho.1 with
      | inl h0 => exact absurd h0 hne
      | inr h => exact h
    · rw [init_final_sum]; exact Nat.le_of_lt ((growMode_iff _ _ _).mp hg)
    · rw [sumBy_initSlots]
      have h : ∀ it, it ∈ items → (initSlot (growMode cap fixed items) it).item.grow = it.grow := by
        intro it _
        cases initSlot_cases (growMode cap fixed items) it with
        | inl hx => rw [hx.2]
        | inr hx => rw [hx.2]
      rw [sumBy_eq_mem h]
      exact hsum
    · intro h0
      match hsome with
      | ⟨it, hit, hne⟩ =>
          have hm : initSlot (growMode cap fixed items) it ∈ initSlots cap fixed items :=
            mem_map_of_mem _ hit
          have hopen : (initSlot (growMode cap fixed items) it).frozen = false := by
            cases initSlot_cases (growMode cap fixed items) it with
            | inr hx => rw [hx.2]
            | inl hx =>
                have hx1 := hx.1
                rw [hg] at hx1
                unfold inflexible at hx1
                have hf : it.factor true = it.grow := rfl
                rw [hf, if_neg hne] at hx1
                have hlt := of_decide_eq_true hx1
                cases hitems it hit with
                | inl h0' => exact absurd h0' hne
                | inr hh =>
                    have : it.base ≤ it.hypo := by
                      unfold Item.hypo; rw [hh.2]; exact clamp_ge_none _ _
                    exact absurd hlt (Nat.not_lt_of_le this)
          have hz := eq_zero_of_sumBy_zero Slot.unfrozen h0 hm
          unfold Slot.unfrozen at hz
          rw [if_neg (ne_true_of_eq_false hopen)] at hz
          exact absurd hz one_ne_zero'
  have hfin := resolve_induct true cap fixed (initialFree cap fixed items) P hstep items.length
    (initSlots cap fixed items) hinit
  have hall := resolve_freezes_all cap fixed items
  unfold resolveSlots at hall ⊢
  rw [hg] at hall ⊢
  exact hfin.2.2.2.2 hall

theorem shrink_size_le (a b : Nat) {e : Slot × Nat}
    (hshape : e.1.frozen = false → e.1.item.hypo ≤ e.1.item.base) :
    (stepSlot false a b e).size ≤ e.1.size := by
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf]; exact Nat.le_refl _
  | false =>
      cases step_frozen_cases (a := a) (b := b) (g := false) hf with
      | inl hz =>
          rw [hz.2, Slot.size_open hf]
          show (evalT false e).1 ≤ e.1.item.base
          exact Nat.le_trans (shrink_target_le e) (hshape hf)
      | inr hz => rw [hz.2]; exact Nat.le_refl _

theorem initSlot_floor_shrink (it : Item) :
    (initSlot false it).floor = if it.shrink = 0 then it.hypo else it.lo := by
  cases initSlot_cases false it with
  | inl hx =>
      rw [hx.2]
      show it.hypo = _
      by_cases h0 : it.shrink = 0
      · rw [if_pos h0]
      · rw [if_neg h0]
        have h1 := hx.1
        unfold inflexible at h1
        have hf : it.factor false = it.shrink := rfl
        rw [hf, if_neg h0, if_neg Bool.false_ne_true] at h1
        exact clamp_raise _ _ _ (of_decide_eq_true h1)
  | inr hx =>
      rw [hx.2]
      show it.lo = _
      have hne : it.shrink ≠ 0 := (inflexible_false hx.1).1
      rw [if_neg hne]

/-- A shrinking line fits its room exactly whenever shrinking can make it fit: when the
    inflexible items at their hypothetical sizes and the flexible ones at their used min main
    sizes fit, every flexible item has a flex shrink factor of at least one, the scaled shrink
    factors total at most `freeCap` and the initial free space fits `freeCap` units, the line
    neither overflows nor falls short. -/
theorem flex_shrink_fits (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = false)
    (hitems : ∀ it, it ∈ items → it.shrink = 0 ∨ factorOne ≤ it.shrink)
    (hroom : fixed + sumBy (fun it => if it.shrink = 0 then it.hypo else it.lo) items ≤ cap)
    (hsum : sumBy (fun it => rawWeight false it.shrink it.base) items ≤ freeCap)
    (hfree : absDiff cap (fixed + sumBy Slot.size (initSlots cap fixed items)) ≤ freeCap) :
    fixed + sumBy id (resolveLine cap fixed items) = cap := by
  rw [resolveLine_sum]
  let Q : List Slot → Prop := fun ss =>
    (∀ s, s ∈ ss → s.frozen = false → s.item.hypo ≤ s.item.base) ∧
    (∀ s, s ∈ ss → s.frozen = false → factorOne ≤ s.item.shrink) ∧
    cap ≤ fixed + sumBy Slot.final ss ∧
    fixed + sumBy Slot.floor ss ≤ cap ∧
    fixed + sumBy Slot.size ss ≤ cap + freeCap ∧
    sumBy (fun s => rawWeight false s.item.shrink s.item.base) ss ≤ freeCap
  have hstep : ∀ ss, Q ss → sumBy Slot.unfrozen ss ≠ 0 →
      Q (round false cap fixed (initialFree cap fixed items) ss) := by
    intro ss hss h0
    match hss with
    | ⟨hshape, hflex, hc, hd, he, hf⟩ =>
    match exists_open h0 with
    | ⟨s0, hs0, hf0⟩ =>
    have hfs : factorOne ≤ sumBy (Slot.factorU false) ss :=
      factor_sum_ge hs0 hf0 (hflex s0 hs0 hf0)
    have hcX : cap ≤ fixed + sumBy Slot.size ss :=
      Nat.le_trans hc (Nat.add_le_add_left (final_le_used_shrink hshape) fixed)
    have habs : absDiff cap (fixed + sumBy Slot.size ss) ≤ freeCap := by
      rw [absDiff_of_ge hcX]
      apply Arith.sub_le_of_le_add
      rw [Nat.add_comm freeCap cap]
      exact he
    have hR := roundFree_exact (R0 := initialFree cap fixed items) hfs habs
    rw [absDiff_of_ge hcX] at hR
    have hraw : sumBy (Slot.rawU false) ss ≤ freeCap :=
      Nat.le_trans (sumBy_le_mem (fun s _ => rawU_le false s)) hf
    have hsnd : sumBy Prod.snd (roundShares false cap fixed (initialFree cap fixed items) ss) =
        roundFree false cap fixed (initialFree cap fixed items) ss := by
      cases Nat.eq_zero_or_pos (weightTotal false ss) with
      | inr hT => exact roundShares_sum_eq hT
      | inl hT =>
          rw [roundShares_sum, hT]
          have hz : pre (roundFree false cap fixed (initialFree cap fixed items) ss) 0 0 = 0 := by
            unfold pre; rw [if_pos rfl]
          rw [hz]
          have hbase : ∀ s, s ∈ ss → s.frozen = false → s.item.base = 0 := by
            intro s hs hfs'
            have hw := eq_zero_of_sumBy_zero _ hT hs
            unfold weightTotal at hw
            rw [divisorFor_one hraw, weight_one hfs'] at hw
            cases Nat.eq_zero_or_pos s.item.base with
            | inl hb0 => exact hb0
            | inr hbp =>
                have hpos := rawWeight_shrink_pos (hflex s hs hfs') hbp
                exact absurd hw (Nat.ne_of_gt hpos)
          have hfin : sumBy Slot.final ss = sumBy Slot.size ss := sumBy_eq_mem (fun s hs => by
            cases hfs' : s.frozen with
            | true => rw [Slot.final_frozen hfs', Slot.size_frozen hfs']
            | false =>
                rw [Slot.final_open hfs', Slot.size_open hfs', hbase s hs hfs']
                exact Nat.eq_zero_of_le_zero
                  (by rw [← hbase s hs hfs']; exact hshape s hs hfs'))
          have hflo : sumBy Slot.floor ss = sumBy Slot.size ss := sumBy_eq_mem (fun s hs => by
            cases hfs' : s.frozen with
            | true => rw [Slot.floor_frozen hfs', Slot.size_frozen hfs']
            | false =>
                rw [Slot.floor_open hfs', Slot.size_open hfs', hbase s hs hfs']
                apply Nat.eq_zero_of_le_zero
                have h1 := Nat.le_trans (clamp_ge_lo s.item.lo s.item.hi s.item.base)
                  (hshape s hs hfs')
                rw [hbase s hs hfs'] at h1
                exact h1)
          rw [hfin] at hc
          rw [hflo] at hd
          rw [hR, Nat.le_antisymm hd hc, Nat.sub_self]
    have hdn : sumBy (dnOf false) (roundShares false cap fixed (initialFree cap fixed items) ss) =
        roundFree false cap fixed (initialFree cap fixed items) ss := by
      have h1 := up_dn_sum false cap fixed (initialFree cap fixed items) ss
      rw [sumBy_up_shrink, Nat.zero_add, hsnd] at h1
      exact h1
    have hexact : cap + sumBy (dnOf false)
        (roundShares false cap fixed (initialFree cap fixed items) ss) =
        fixed + sumBy Slot.size ss := by
      rw [hdn, hR, Nat.add_comm]
      exact Arith.sub_add_cancel _ _ hcX
    have hsize : sumBy Slot.size (round false cap fixed (initialFree cap fixed items) ss) ≤
        sumBy Slot.size ss := by
      rw [round_sum, ← sumBy_fst (f := Slot.size) (roundShares_fst false cap fixed
        (initialFree cap fixed items) ss)]
      exact sumBy_le_mem (fun e hm => shrink_size_le _ _ (fun hfe =>
        hshape e.1 (mem_roundShares hm) hfe))
    exact ⟨fun s hs hfs' => hshape s (round_open hs hfs') hfs',
      fun s hs hfs' => hflex s (round_open hs hfs') hfs',
      round_shrink_bound hshape hc,
      round_shrink_floor hd hexact,
      Nat.le_trans (Nat.add_le_add_left hsize fixed) he,
      by rw [round_sum_item (fun it => rawWeight false it.shrink it.base)]; exact hf⟩
  have hshape0 : ∀ s, s ∈ initSlots cap fixed items → s.frozen = false →
      s.item.hypo ≤ s.item.base := fun s hs hf => (init_open hs hf).2.2.2 hg
  have hinit : Q (initSlots cap fixed items) := by
    have hmode : cap ≤ fixed + sumBy Item.hypo items :=
      Nat.le_of_not_lt (fun h => by
        rw [(growMode_iff _ _ _).mpr h] at hg; exact Bool.noConfusion hg)
    refine ⟨hshape0, ?_, ?_, ?_, ?_, ?_⟩
    · intro s hs hf
      have ho := init_open hs hf
      have hne : s.item.shrink ≠ 0 := by
        have h := ho.2.1
        rw [hg] at h
        exact h
      cases hitems s.item ho.1 with
      | inl h0 => exact absurd h0 hne
      | inr h => exact h
    · rw [init_final_sum]; exact hmode
    · refine Nat.le_trans ?_ hroom
      apply Nat.add_le_add_left
      rw [sumBy_initSlots, hg]
      exact Nat.le_of_eq (sumBy_eq_mem (fun it _ => initSlot_floor_shrink it))
    · have hcX : cap ≤ fixed + sumBy Slot.size (initSlots cap fixed items) := by
        refine Nat.le_trans hmode (Nat.add_le_add_left ?_ fixed)
        rw [← init_final_sum cap fixed items]
        exact final_le_used_shrink hshape0
      rw [absDiff_of_ge hcX] at hfree
      have h := Nat.add_le_add_right hfree cap
      rw [Arith.sub_add_cancel _ _ hcX, Nat.add_comm freeCap] at h
      exact h
    · rw [sumBy_initSlots]
      have h : ∀ it, it ∈ items → rawWeight false (initSlot (growMode cap fixed items) it).item.shrink
          (initSlot (growMode cap fixed items) it).item.base = rawWeight false it.shrink it.base := by
        intro it _
        cases initSlot_cases (growMode cap fixed items) it with
        | inl hx => rw [hx.2]
        | inr hx => rw [hx.2]
      rw [sumBy_eq_mem h]
      exact hsum
  have hfin := resolve_induct false cap fixed (initialFree cap fixed items) Q hstep items.length
    (initSlots cap fixed items) hinit
  have hall := resolve_freezes_all cap fixed items
  unfold resolveSlots at hall ⊢
  rw [hg] at hall ⊢
  match hfin with
  | ⟨_, _, hc, hd, _, _⟩ =>
      have hff : sumBy Slot.floor (resolve false cap fixed (initialFree cap fixed items)
          items.length (initSlots cap fixed items)) =
          sumBy Slot.final (resolve false cap fixed (initialFree cap fixed items)
          items.length (initSlots cap fixed items)) := sumBy_eq_mem (fun s hs => by
        have h0 := eq_zero_of_sumBy_zero Slot.unfrozen hall hs
        cases hfs : s.frozen with
        | true => rw [Slot.floor_frozen hfs, Slot.final_frozen hfs]
        | false =>
            unfold Slot.unfrozen at h0
            rw [if_neg (ne_true_of_eq_false hfs)] at h0
            exact absurd h0 one_ne_zero')
      rw [hff] at hd
      exact Nat.le_antisymm hd hc

/-! ### Proportional distribution -/

theorem map_congr_mem {α β : Type} {f h : α → β} :
    ∀ {l : List α}, (∀ a, a ∈ l → f a = h a) → l.map f = l.map h
  | [], _ => rfl
  | a :: r, hp => by
      show f a :: r.map f = h a :: r.map h
      rw [hp a (List.Mem.head r), map_congr_mem (fun b hb => hp b (List.Mem.tail a hb))]

theorem map_fst_eq {es : List (Slot × Nat)} {ss : List Slot} (h : es.map Prod.fst = ss)
    {f : Slot × Nat → Slot} (hf : ∀ e, e ∈ es → f e = e.1) : es.map f = ss := by
  rw [← h]
  exact map_congr_mem hf

/-- When the first round clamps nothing, the loop ends with it: every unfrozen item is frozen
    at its flex base size plus (growing) or minus (shrinking) its share. -/
theorem resolve_one_round {g : Bool} {cap fixed R0 n : Nat} {ss : List Slot}
    (hn : sumBy Slot.unfrozen ss ≤ n)
    (hv : ∀ e, e ∈ roundShares g cap fixed R0 ss → vminOf g e = 0 ∧ vmaxOf g e = 0) :
    resolve g cap fixed R0 n ss = (roundShares g cap fixed R0 ss).map (stepSlot g 0 0) := by
  by_cases h0 : sumBy Slot.unfrozen ss = 0
  · rw [resolve_done g cap fixed R0 n ss h0]
    apply (map_fst_eq (roundShares_fst g cap fixed R0 ss) _).symm
    intro e he
    have hz := eq_zero_of_sumBy_zero Slot.unfrozen h0 (mem_roundShares he)
    cases hf : e.1.frozen with
    | true => exact step_frozen hf
    | false =>
        unfold Slot.unfrozen at hz
        rw [if_neg (ne_true_of_eq_false hf)] at hz
        exact absurd hz one_ne_zero'
  · have hsmin : sumBy (vminOf g) (roundShares g cap fixed R0 ss) = 0 := by
      rw [sumBy_eq_mem (g := fun _ => 0) (fun e he => (hv e he).1)]; exact sumBy_zero _
    have hsmax : sumBy (vmaxOf g) (roundShares g cap fixed R0 ss) = 0 := by
      rw [sumBy_eq_mem (g := fun _ => 0) (fun e he => (hv e he).2)]; exact sumBy_zero _
    have hround : round g cap fixed R0 ss = (roundShares g cap fixed R0 ss).map (stepSlot g 0 0) := by
      show (roundShares g cap fixed R0 ss).map (stepSlot g (sumBy (vminOf g)
        (roundShares g cap fixed R0 ss)) (sumBy (vmaxOf g) (roundShares g cap fixed R0 ss))) = _
      rw [hsmin, hsmax]
    have hdone : sumBy Slot.unfrozen ((roundShares g cap fixed R0 ss).map (stepSlot g 0 0)) = 0 := by
      rw [sumBy_map]
      rw [sumBy_eq_mem (g := fun _ => 0) (fun e _ => by
        show (stepSlot g 0 0 e).unfrozen = 0
        cases hf : e.1.frozen with
        | true =>
            rw [step_frozen hf]; unfold Slot.unfrozen; rw [if_pos hf]
        | false =>
            rw [step_freeze hf (freeze_zero_total _ _ rfl)]
            rfl)]
      exact sumBy_zero _
    cases n with
    | zero => exact absurd (Nat.eq_zero_of_le_zero hn) h0
    | succ n' =>
        show (if sumBy Slot.unfrozen ss = 0 then ss else
          resolve g cap fixed R0 n' (round g cap fixed R0 ss)) = _
        rw [if_neg h0, hround]
        exact resolve_done g cap fixed R0 n' _ hdone

theorem initSlots_count (cap fixed : Nat) (items : List Item) :
    sumBy Slot.unfrozen (initSlots cap fixed items) ≤ items.length := by
  rw [sumBy_initSlots]
  exact sumBy_le_length _ (fun it => unfrozen_le_one _) items

/-- Growing with no item's clamp in the way (every growing item has no max main size and a
    flex base size at least its min main size), each growing item ends at its flex base size
    plus its share of the free space: shares are proportional to the flex grow factors
    (`round_share_proportional`, `weight_grow`) and add up to the free space exactly
    (`roundShares_sum_eq`). -/
theorem flex_grow_proportional (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = true)
    (hitems : ∀ it, it ∈ items → it.grow = 0 ∨ (it.hi = none ∧ it.lo ≤ it.base)) :
    resolveSlots cap fixed items =
      (roundShares true cap fixed (initialFree cap fixed items) (initSlots cap fixed items)).map
        (fun e => if e.1.frozen then e.1 else ⟨e.1.item, true, e.1.item.base + e.2⟩) := by
  have hev : ∀ e, e ∈ roundShares true cap fixed (initialFree cap fixed items)
      (initSlots cap fixed items) → e.1.frozen = false → (evalT true e).1 = e.1.item.base + e.2 := by
    intro e he hf
    have ho := init_open (mem_roundShares he) hf
    have hne : e.1.item.grow ≠ 0 := by have h := ho.2.1; rw [hg] at h; exact h
    cases hitems e.1.item ho.1 with
    | inl h0 => exact absurd h0 hne
    | inr hh =>
        show clampSize e.1.item.lo e.1.item.hi (e.1.item.base + e.2) = _
        rw [hh.1]
        exact clamp_id (Nat.le_trans hh.2 (Nat.le_add_right _ _))
  unfold resolveSlots
  rw [hg]
  rw [resolve_one_round (initSlots_count cap fixed items) (fun e he => by
    cases hf : e.1.frozen with
    | true => exact ⟨vmin_frozen hf, vmax_frozen hf⟩
    | false =>
        rw [vmin_open hf, vmax_open hf]
        show (evalT true e).1 - (e.1.item.base + e.2) = 0 ∧ e.1.item.base + e.2 - (evalT true e).1 = 0
        rw [hev e he hf, Nat.sub_self]
        exact ⟨rfl, rfl⟩)]
  apply map_congr_mem
  intro e he
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf, if_pos rfl]
  | false =>
      rw [step_freeze hf (freeze_zero_total _ _ rfl), if_neg Bool.false_ne_true, hev e he hf]

/-- Shrinking with no item's clamp in the way (every shrinking item has no max main size and
    loses no more than its flex base size above its min main size), each shrinking item ends
    at its flex base size minus its share: shares are proportional to the scaled flex shrink
    factors, flex shrink factor times flex base size (`round_share_proportional`,
    `weight_shrink`). -/
theorem flex_shrink_proportional (cap fixed : Nat) (items : List Item)
    (hg : growMode cap fixed items = false)
    (hfit : ∀ e, e ∈ roundShares false cap fixed (initialFree cap fixed items)
      (initSlots cap fixed items) → e.1.frozen = false →
      e.1.item.hi = none ∧ e.1.item.lo + e.2 ≤ e.1.item.base) :
    resolveSlots cap fixed items =
      (roundShares false cap fixed (initialFree cap fixed items) (initSlots cap fixed items)).map
        (fun e => if e.1.frozen then e.1 else ⟨e.1.item, true, e.1.item.base - e.2⟩) := by
  have hev : ∀ e, e ∈ roundShares false cap fixed (initialFree cap fixed items)
      (initSlots cap fixed items) → e.1.frozen = false →
      (evalT false e).1 = e.1.item.base - e.2 ∧ (evalT false e).1 + e.2 = e.1.item.base := by
    intro e he hf
    have hh := hfit e he hf
    have hle : e.2 ≤ e.1.item.base := Nat.le_trans (Nat.le_add_left _ _) hh.2
    have hlo : e.1.item.lo ≤ e.1.item.base - e.2 := by
      apply Arith.le_of_add_le_add_right e.2
      rw [Arith.sub_add_cancel _ _ hle]
      exact hh.2
    have hc : (evalT false e).1 = e.1.item.base - e.2 := by
      show clampSize e.1.item.lo e.1.item.hi (e.1.item.base - e.2) = _
      rw [hh.1]
      exact clamp_id hlo
    refine ⟨hc, ?_⟩
    rw [hc]
    exact Arith.sub_add_cancel _ _ hle
  unfold resolveSlots
  rw [hg]
  rw [resolve_one_round (initSlots_count cap fixed items) (fun e he => by
    cases hf : e.1.frozen with
    | true => exact ⟨vmin_frozen hf, vmax_frozen hf⟩
    | false =>
        rw [vmin_open hf, vmax_open hf]
        show (evalT false e).1 + e.2 - e.1.item.base = 0 ∧
          e.1.item.base - ((evalT false e).1 + e.2) = 0
        rw [(hev e he hf).2, Nat.sub_self]
        exact ⟨rfl, rfl⟩)]
  apply map_congr_mem
  intro e he
  cases hf : e.1.frozen with
  | true => rw [step_frozen hf, if_pos rfl]
  | false =>
      rw [step_freeze hf (freeze_zero_total _ _ rfl), if_neg Bool.false_ne_true,
        (hev e he hf).1]

/-! ### What each round asks of the kernels -/

theorem withShares_calls (g : Bool) (R T q : Nat) :
    ∀ (P : Nat) (ss : List Slot), P + sumBy (Slot.weight g q) ss ≤ T →
      ∀ e, e ∈ withShares g R T q P ss →
        ∃ P', P' + e.1.weight g q ≤ T ∧ e.2 = shareOf R P' (e.1.weight g q) T
  | P, s :: r, h, e, hm => by
      have hP : P + s.weight g q + sumBy (Slot.weight g q) r ≤ T := by
        rw [Nat.add_assoc]; exact h
      cases hm with
      | head _ => exact ⟨P, Nat.le_trans (Nat.le_add_right _ _) hP, rfl⟩
      | tail _ hm' => exact withShares_calls g R T q _ r hP e hm'

/-- Every share of a round is what the share kernel returns for a cumulative weight `P` with
    `P + w ≤ T`: the kernel's guard always holds. -/
theorem roundShares_calls (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    ∀ e, e ∈ roundShares g cap fixed R0 ss → ∃ P,
      shareFields (roundFree g cap fixed R0 ss) P (e.1.weight g (divisorFor g ss))
        (weightTotal g ss) = (true, e.2) := by
  intro e he
  match withShares_calls g (roundFree g cap fixed R0 ss) (weightTotal g ss) (divisorFor g ss) 0 ss
      (by rw [Nat.zero_add]; exact Nat.le_refl _) e he with
  | ⟨P, hP, hs⟩ => exact ⟨P, by rw [share_fields_ok hP, hs]⟩

/-- Each share is within one unit of the exact proportional share `R * w / T`. -/
theorem round_share_proportional (g : Bool) (cap fixed R0 : Nat) (ss : List Slot)
    (hT : 0 < weightTotal g ss) :
    ∀ e, e ∈ roundShares g cap fixed R0 ss →
      e.2 * weightTotal g ss <
          roundFree g cap fixed R0 ss * e.1.weight g (divisorFor g ss) + weightTotal g ss ∧
      roundFree g cap fixed R0 ss * e.1.weight g (divisorFor g ss) <
          e.2 * weightTotal g ss + weightTotal g ss := by
  intro e he
  match withShares_mem g _ _ _ he with
  | ⟨P, hs⟩ => rw [hs]; exact share_proportional _ P _ hT

theorem zero_div' (q : Nat) (hq : 0 < q) : 0 / q = 0 :=
  div_unique hq (Nat.le_of_eq (Nat.zero_mul q)) (by rw [Nat.zero_add, Nat.one_mul]; exact hq)

/-- The kernels' inputs fit `u32`: the round's free space and its weight total. -/
theorem round_inputs_fit (g : Bool) (cap fixed R0 : Nat) (ss : List Slot) :
    roundFree g cap fixed R0 ss ≤ freeCap ∧ weightTotal g ss ≤ freeCap := by
  refine ⟨Nat.le_trans (limitFree_le _ _ _) (satFree_le_cap _), ?_⟩
  unfold weightTotal divisorFor
  have hq := divisor_pos (sumBy (Slot.rawU g) ss)
  have h : ∀ (q : Nat), 0 < q → ∀ s, s ∈ ss → s.weight g q = s.rawU g / q := by
    intro q hq' s _
    by_cases hf : s.frozen = true
    · have h1 : s.weight g q = 0 := by unfold Slot.weight; rw [if_pos hf]
      have h2 : s.rawU g = 0 := by unfold Slot.rawU; rw [if_pos hf]
      rw [h1, h2, zero_div' _ hq']
    · have h1 : s.weight g q = rawWeight g (s.item.factor g) s.item.base / q := by
        unfold Slot.weight; rw [if_neg hf]
      have h2 : s.rawU g = rawWeight g (s.item.factor g) s.item.base := by
        unfold Slot.rawU; rw [if_neg hf]
      rw [h1, h2]
  rw [sumBy_eq_mem (h _ hq)]
  exact Nat.le_trans (sumBy_div_le _ _ hq ss) (reduce_total_fits _)

/-- The reduction kernel's guard holds for every unfrozen item and returns its weight. -/
theorem reduce_calls (g : Bool) {ss : List Slot} {s : Slot} (hs : s ∈ ss)
    (hf : s.frozen = false) :
    reduceFields (rawWeight g (s.item.factor g) s.item.base) (sumBy (Slot.rawU g) ss) =
      (true, s.weight g (divisorFor g ss)) := by
  have hle : rawWeight g (s.item.factor g) s.item.base ≤ sumBy (Slot.rawU g) ss := by
    have h := mem_le_sumBy (Slot.rawU g) hs
    unfold Slot.rawU at h
    rw [if_neg (ne_true_of_eq_false hf)] at h
    exact h
  unfold reduceFields Slot.weight divisorFor
  rw [if_pos hle, if_neg (ne_true_of_eq_false hf)]

/-- Growing, an item's weight is its flex grow factor whenever the line's weights fit. -/
theorem weight_grow {ss : List Slot} {s : Slot} (hfit : sumBy (Slot.rawU true) ss ≤ freeCap)
    (hf : s.frozen = false) : s.weight true (divisorFor true ss) = s.item.grow := by
  rw [divisorFor_one hfit, weight_one hf]
  rfl

/-- Shrinking, an item's weight is its scaled flex shrink factor, flex shrink factor times
    inner flex base size, whenever the line's weights fit. -/
theorem weight_shrink {ss : List Slot} {s : Slot} (hfit : sumBy (Slot.rawU false) ss ≤ freeCap)
    (hf : s.frozen = false) :
    s.weight false (divisorFor false ss) = s.item.shrink * s.item.base / factorOne := by
  rw [divisorFor_one hfit, weight_one hf]
  rfl

/-! ### Painting: snapped edges tile the line -/

/-- The painted widths of consecutive sizes placed from unit position `o`: each is the
    difference of its snapped edges. -/
def pxWidths : Nat → List Nat → List Nat
  | _, [] => []
  | o, u :: r => (pxSnap (o + u) - pxSnap o) :: pxWidths (o + u) r

theorem pxSnap_pre (u : Nat) : pxSnap u = pre 1 u 64 := by
  unfold pxSnap pre
  rw [if_neg (by decide), Nat.one_mul]

/-- Painted widths add up to the snapped extent: no pixel gap, no pixel overlap. -/
theorem px_widths_sum : ∀ (o : Nat) (l : List Nat),
    sumBy id (pxWidths o l) + pxSnap o = pxSnap (o + sumBy id l)
  | o, [] => by show 0 + pxSnap o = pxSnap (o + 0); rw [Nat.zero_add, Nat.add_zero]
  | o, u :: r => by
      show pxSnap (o + u) - pxSnap o + sumBy id (pxWidths (o + u) r) + pxSnap o =
        pxSnap (o + (u + sumBy id r))
      rw [Nat.add_right_comm, Arith.sub_add_cancel _ _ (pxSnap_mono (Nat.le_add_right o u)),
        Nat.add_comm, px_widths_sum (o + u) r, Nat.add_assoc]

/-- Each painted width is within one pixel of its exact size (`u / 64` px). -/
theorem px_width_close (o u : Nat) :
    (pxSnap (o + u) - pxSnap o) * 64 < u + 64 ∧ u < (pxSnap (o + u) - pxSnap o) * 64 + 64 := by
  have h := share_proportional (T := 64) 1 o u (by decide)
  unfold shareOf at h
  rw [← pxSnap_pre, ← pxSnap_pre, Nat.one_mul] at h
  exact h

/-! ### Examples (units of 1/64 px) -/

/-- Six `flex: 1` items in a 100px line: the shares add up to the line exactly (1067 + 1066 +
    1067 + 1067 + 1066 + 1067 = 6400 units), and the painted widths tile its 100 pixels. A
    `flex: 0.5` item beside an inflexible item whose min size makes its hypothetical size 100px,
    in a 200px line, gets half of the 100px of initial free space (step 4 counts the frozen item
    at its hypothetical size): 50px. A 200px and a 100px item shrinking into 100px lose
    200px in proportion 2:1. -/
theorem flex_examples :
    resolveLine 6400 0 [⟨0, 0, none, 1000000, 1000000⟩, ⟨0, 0, none, 1000000, 1000000⟩,
      ⟨0, 0, none, 1000000, 1000000⟩, ⟨0, 0, none, 1000000, 1000000⟩,
      ⟨0, 0, none, 1000000, 1000000⟩, ⟨0, 0, none, 1000000, 1000000⟩] =
      [1067, 1066, 1067, 1067, 1066, 1067] ∧
    pxWidths 0 [1067, 1066, 1067, 1067, 1066, 1067] = [17, 16, 17, 17, 16, 17] ∧
    resolveLine 12800 0 [⟨0, 0, none, 500000, 1000000⟩, ⟨0, 6400, none, 0, 1000000⟩] =
      [3200, 6400] ∧
    resolveLine 6400 0 [⟨12800, 0, none, 0, 1000000⟩, ⟨6400, 0, none, 0, 1000000⟩] =
      [4267, 2133] ∧
    autoMin 9600 none (some 3200) false = 3200 ∧
    autoMin 9600 none none true = 0 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

end Flex

/-! ## Text: bidi reordering (UAX #9 rule L2) and line breaking (UAX #14, CSS Text 3) (G2)

`src/layout/bidi.rs` (`line_order`, `visual_line`) puts each line of a block in display order;
`src/layout/inline.rs` (`push_text`, `wrap_pieces`, `layout_inline_rich`,
`layout_inline_legacy`) cuts text into atoms and breaks lines; `src/layout/linebreak.rs`
(`break_pieces`) finds the UAX #14 opportunities inside a word. The crates stay trusted and are
checked by the Unicode conformance files (`unicode-bidi` resolves the paragraph, rules P2 to
I2; `unicode-linebreak` holds the UAX #14 pair table). This section states what webfold
computes itself, and as theorems what must never happen: a line whose characters are not each
drawn exactly once, a left-to-right line (all levels even) drawn in any order but the logical
one, a no-break space that collapses or ends a word, a soft wrap opportunity under `nowrap` or
`pre`, a break where there is no soft wrap opportunity (inside a word), an empty line, a break
while the next segment still fits (first fit), a segment set on a line it overflows while a
break is allowed before it, a break in a paragraph that fits, and a decision that saturated
`u64` widths change.

Sources, each read as the rule it states:
* UAX #9 (Unicode 16.0.0) 3.4 rule L2: "From the highest level found in the text to the lowest
  odd level on each line, including intermediate levels not actually present in the text,
  reverse any contiguous sequence of characters that are at that level or higher." Rule L1
  fixes the levels first; rule X9 removes the embedding controls, which take no part in L2.
* UAX #14 (Unicode 15.0.0): LB7 (`× SP`), LB12 (`GL ×`) and LB12a (`[^SP BA HY] × GL`): no
  break before a space, nor around a no-break space (U+00A0, U+2007, U+202F are class GL);
  LB18 (`SP ÷`): a break after spaces.
* CSS Text 3 section 3, the table of `white-space`: "Wrap lines" (no for `pre` and `nowrap`),
  "Spaces and tabs" (collapse for `normal`, `nowrap`, `pre-line`; preserve for `pre`,
  `pre-wrap`, `break-spaces`), "Spaces at end of line" (`break-spaces` keeps them; the others
  remove or hang them).
* CSS Text 3 section 4: "document white space characters" are "spaces (U+0020), tabs (U+0009),
  and segment breaks (such as line feeds, U+000A)"; only they are processed by `white-space`.
  Section 4.1.3: collapsible spaces at the end of a line are removed, preserved ones hang.
* CSS Text 3 section 5: "Wrapping is only performed at an allowed break point, called a soft
  wrap opportunity"; 5.1: "For soft wrap opportunities created by characters that disappear
  at the line break (e.g. U+0020 SPACE), properties on the box directly containing that
  character control the line breaking at that opportunity. For soft wrap opportunities
  defined by the boundary between two characters or atomic inlines, the white-space property
  on the nearest common ancestor of the two characters controls breaking."
* CSS Text 3 section 5.5, `overflow-wrap: normal` (the initial value; webfold reads neither
  `overflow-wrap` nor `word-break`): "Lines may break only at allowed break points", so a
  segment wider than the line overflows it instead of being broken.

Deliberate readings:
* Levels are natural numbers (at most 126 in UAX #9; `u8` in the kernels), given for the
  characters of one line that rule X9 keeps, after rule L1, in logical order.
* Line breaking is first fit, as Chromium's line breaker: a line takes segments while the next
  one fits beside what it holds. A paragraph is the run of atoms between two forced breaks;
  collapsible spaces at the start of a line are removed before the breaker sees the atoms.
* An atom carries its advance, whether a soft wrap opportunity precedes it (UAX #14 at that
  point, gated by `softWrap` with the governing `white-space`), and whether it is a space that
  hangs at the end of a line. A segment is an atom with an opportunity before it and the atoms
  up to the next opportunity; it fits when its width without its trailing hanging spaces fits.
  Spaces inside a line count toward the width of the segments after them (`advance`).
* Every collapsible or preserved space that ends a word has an opportunity after it (LB18);
  LB14 to LB17, which forbid some breaks after spaces, are not applied. CSS Text 3 section 5.1
  makes only the classes WJ, ZW, GL and ZWJ mandatory ("line breaking behavior defined for the
  WJ, ZW, GL, and ZWJ Unicode line breaking classes in [UAX14] must be honored"); GL is kept.
* Widths are `u64` layout units in the kernels. The segment widths and line widths are
  saturated at `2^64 - 1` (`sat`); on any line narrower than that, saturation never changes a
  decision (`breakLines_sat`).

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its function here. The loops (the scans of a
line's levels, the passes of rule L2 and the runs each pass reverses; the right-to-left scan
of segment widths and the left-to-right scan of decisions) stay in Rust and are exactly the
recursions `maxFrom`, `minFrom`, `passes`, `revRuns`, `contStateSat`, `segStateSat` and
`fillSat` below. `white-space` values are passed as `WhiteSpace.code`.
* `bidi_level_max(acc: u8, level: u8) -> u8` is `maxStep`.
* `bidi_level_min(acc: u8, level: u8) -> u8` is `minStep`.
* `bidi_lowest_odd(min_level: u8) -> u8` is `lowestOdd`.
* `bidi_pass_runs(lowest_odd: u8, pass: u8) -> bool` is `passRuns`.
* `bidi_in_pass(pass: u8, level: u8) -> bool` is `inPass`.
* `bidi_is_rtl(level: u8) -> bool` is `isRtl`.
* `ws_wraps(ws: u8) -> bool`, `ws_collapses(ws: u8) -> bool` and
  `ws_end_spaces_hang(ws: u8) -> bool` are `WhiteSpace.wraps`, `WhiteSpace.collapses` and
  `WhiteSpace.endSpacesHang` of `WhiteSpace.ofCode ws`.
* `css_doc_white_space(c: u32) -> bool` is `docWhiteSpace`.
* `soft_wrap(ws: u8, uax14: bool) -> bool` is `softWrap (WhiteSpace.ofCode ws)`.
* `line_seg_step(w: u64, hang: bool, rest_w: u64, rest_seen: bool) -> (u64, bool)` is
  `segStepSat (2^64 - 1)`.
* `line_break_before(line_empty: bool, opportunity: bool, line_w: u64, seg_w: u64,
  avail: u64) -> bool` is `breakBefore` (an overflowing sum does not fit).
* `line_advance(broke: bool, line_w: u64, w: u64) -> u64` is `sat (2^64 - 1) ∘ advance`.
-/

namespace Text

/-! ### List facts (no `propext`) -/

theorem app_nil {α : Type} : ∀ (l : List α), l ++ [] = l
  | [] => rfl
  | a :: l => congrArg (List.cons a) (app_nil l)

theorem app_assoc {α : Type} : ∀ (a b c : List α), a ++ b ++ c = a ++ (b ++ c)
  | [], _, _ => rfl
  | x :: a, b, c => congrArg (List.cons x) (app_assoc a b c)

theorem perm_refl {α : Type} : ∀ (l : List α), List.Perm l l
  | [] => .nil
  | a :: l => .cons a (perm_refl l)

theorem perm_middle {α : Type} (a : α) :
    ∀ (l₁ l₂ : List α), List.Perm (a :: (l₁ ++ l₂)) (l₁ ++ a :: l₂)
  | [], _ => perm_refl _
  | b :: l₁, l₂ => .trans (.swap b a _) (.cons b (perm_middle a l₁ l₂))

theorem perm_append_left {α : Type} {a b : List α} (h : List.Perm a b) :
    ∀ (l : List α), List.Perm (l ++ a) (l ++ b)
  | [] => h
  | x :: l => .cons x (perm_append_left h l)

theorem perm_map {α β : Type} (f : α → β) {l₁ l₂ : List α} (h : List.Perm l₁ l₂) :
    List.Perm (l₁.map f) (l₂.map f) := by
  induction h with
  | nil => exact .nil
  | cons x _ ih => exact .cons (f x) ih
  | swap x y l => exact .swap (f x) (f y) (l.map f)
  | trans _ _ ih₁ ih₂ => exact .trans ih₁ ih₂

/-- `reverseAux a l` is `a` reversed, then `l`. -/
theorem reverseAux_eq {α : Type} :
    ∀ (a l : List α), List.reverseAux a l = List.reverseAux a [] ++ l
  | [], _ => rfl
  | x :: a, l => by
      show List.reverseAux a (x :: l) = List.reverseAux a [x] ++ l
      rw [reverseAux_eq a (x :: l), reverseAux_eq a [x], app_assoc]
      rfl

/-- Every element of a list satisfies `Q`. -/
def All {α : Type} (Q : α → Prop) : List α → Prop
  | [] => True
  | x :: xs => Q x ∧ All Q xs

theorem all_append {α : Type} {Q : α → Prop} :
    ∀ {a b : List α}, All Q a → All Q b → All Q (a ++ b)
  | [], _, _, hb => hb
  | _ :: _, _, ⟨hx, ha⟩, hb => ⟨hx, all_append ha hb⟩

theorem all_of_mem {α : Type} {Q : α → Prop} :
    ∀ (l : List α), (∀ x, x ∈ l → Q x) → All Q l
  | [], _ => True.intro
  | x :: l, h => ⟨h x (.head l), all_of_mem l (fun y hy => h y (.tail x hy))⟩

/-! ### Rule L2: reversing runs -/

/-- One pass of rule L2 over a line: every maximal run of consecutive entries satisfying `p`
    is reversed in place, the other entries keep their place. `acc` holds the part of the
    current run already read, reversed. -/
def revRuns {α : Type} (p : α → Bool) (acc : List α) : List α → List α
  | [] => acc
  | x :: xs => cond (p x) (revRuns p (x :: acc) xs) (acc ++ x :: revRuns p [] xs)

theorem revRuns_nil {α : Type} (p : α → Bool) (acc : List α) : revRuns p acc [] = acc := rfl

theorem revRuns_in {α : Type} (p : α → Bool) (acc : List α) (x : α) (xs : List α)
    (h : p x = true) : revRuns p acc (x :: xs) = revRuns p (x :: acc) xs := by
  show cond (p x) _ _ = _
  rw [h]
  rfl

theorem revRuns_out {α : Type} (p : α → Bool) (acc : List α) (x : α) (xs : List α)
    (h : p x = false) : revRuns p acc (x :: xs) = acc ++ x :: revRuns p [] xs := by
  show cond (p x) _ _ = _
  rw [h]
  rfl

/-- A pass only moves entries. -/
theorem revRuns_perm {α : Type} (p : α → Bool) :
    ∀ (l acc : List α), List.Perm (revRuns p acc l) (acc ++ l)
  | [], acc => (congrArg (List.Perm acc) (app_nil acc)).mpr (perm_refl acc)
  | x :: xs, acc => by
      cases hx : p x with
      | true =>
          rw [revRuns_in p acc x xs hx]
          exact .trans (revRuns_perm p xs (x :: acc)) (perm_middle x acc xs)
      | false =>
          rw [revRuns_out p acc x xs hx]
          exact perm_append_left (.cons x (revRuns_perm p xs [])) acc

/-- A pass keeps every property its entries share. -/
theorem revRuns_all {α : Type} (p : α → Bool) {Q : α → Prop} :
    ∀ (l acc : List α), All Q acc → All Q l → All Q (revRuns p acc l)
  | [], _, ha, _ => ha
  | x :: xs, acc, ha, ⟨hx, hl⟩ => by
      cases h : p x with
      | true => rw [revRuns_in p acc x xs h]; exact revRuns_all p xs (x :: acc) ⟨hx, ha⟩ hl
      | false =>
          rw [revRuns_out p acc x xs h]
          exact all_append ha ⟨hx, revRuns_all p xs [] True.intro hl⟩

/-- Reading a run that continues the current one. -/
theorem revRuns_run {α : Type} (p : α → Bool) :
    ∀ (r ys acc : List α), All (fun x => p x = true) r →
      revRuns p acc (r ++ ys) = revRuns p (List.reverseAux r acc) ys
  | [], _, _, _ => rfl
  | x :: r, ys, acc, ⟨hx, hr⟩ => by
      show revRuns p acc (x :: (r ++ ys)) = _
      rw [revRuns_in p acc x _ hx]
      exact revRuns_run p r ys (x :: acc) hr

theorem revRuns_twice_acc {α : Type} (p : α → Bool) :
    ∀ (xs acc : List α), All (fun x => p x = true) acc →
      revRuns p [] (revRuns p acc xs) = List.reverseAux acc xs
  | [], acc, ha => by
      rw [revRuns_nil]
      have h := revRuns_run p acc [] [] ha
      rw [app_nil] at h
      exact h
  | x :: xs, acc, ha => by
      cases hx : p x with
      | true =>
          rw [revRuns_in p acc x xs hx]
          exact revRuns_twice_acc p xs (x :: acc) ⟨hx, ha⟩
      | false =>
          rw [revRuns_out p acc x xs hx, revRuns_run p acc _ [] ha, revRuns_out p _ x _ hx,
            revRuns_twice_acc p xs [] True.intro, reverseAux_eq acc (x :: xs)]
          rfl

/-- A pass undoes itself. -/
theorem revRuns_twice {α : Type} (p : α → Bool) (l : List α) :
    revRuns p [] (revRuns p [] l) = l :=
  revRuns_twice_acc p l [] True.intro

/-- Two passes whose run tests agree on every entry are the same pass. -/
theorem revRuns_congr {α : Type} (p q : α → Bool) :
    ∀ (l acc : List α), All (fun x => p x = q x) l → revRuns p acc l = revRuns q acc l
  | [], _, _ => rfl
  | x :: xs, acc, ⟨hx, hl⟩ => by
      show cond (p x) _ _ = cond (q x) _ _
      rw [hx, revRuns_congr p q xs (x :: acc) hl, revRuns_congr p q xs [] hl]


/-! ### Rule L2 over resolved levels -/

/-- The characters of a line as (resolved level, logical index) pairs, from index `i`. -/
def indexed (i : Nat) : List Nat → List (Nat × Nat)
  | [] => []
  | x :: xs => (x, i) :: indexed (i + 1) xs

/-- One step of the highest-level scan. -/
def maxStep (m y : Nat) : Nat := cond (Nat.ble y m) m y

/-- One step of the lowest-level scan. -/
def minStep (m y : Nat) : Nat := cond (Nat.ble m y) m y

/-- Whether a level is right-to-left (odd). -/
def isRtl (level : Nat) : Bool := Nat.beq (level % 2) 1

/-- Whether pass `k` reverses a character at `level` (rule L2: "at that level or higher"). -/
def inPass (k level : Nat) : Bool := Nat.ble k level

/-- Whether pass `k` runs on a line whose lowest odd level is `lo`. -/
def passRuns (lo k : Nat) : Bool := Nat.ble lo k

/-- The pass for level `k`: reverse every maximal run of characters at level `k` or higher. -/
def pass (k : Nat) (l : List (Nat × Nat)) : List (Nat × Nat) :=
  revRuns (fun x => inPass k x.1) [] l

/-- The passes for levels `hi`, `hi - 1`, ..., down to `lo`, highest first (none when
    `hi < lo`). There is no pass for level 0: `lo` is odd, so at least 1. -/
def passes (lo : Nat) : Nat → List (Nat × Nat) → List (Nat × Nat)
  | 0, l => l
  | hi + 1, l => cond (passRuns lo (hi + 1)) (passes lo hi (pass (hi + 1) l)) l

/-- The larger of `m` and the levels of `l`. -/
def maxFrom (m : Nat) : List Nat → Nat
  | [] => m
  | y :: ys => maxFrom (maxStep m y) ys

/-- The smaller of `m` and the levels of `l`. -/
def minFrom (m : Nat) : List Nat → Nat
  | [] => m
  | y :: ys => minFrom (minStep m y) ys

/-- The highest level of a line (0 for an empty line). -/
def maxLevel : List Nat → Nat
  | [] => 0
  | x :: xs => maxFrom x xs

/-- The lowest level of a line (0 for an empty line). -/
def minLevel : List Nat → Nat
  | [] => 0
  | x :: xs => minFrom x xs

/-- The lowest odd level at or above `m`. -/
def lowestOdd (m : Nat) : Nat := cond (isRtl m) m (m + 1)

/-- UAX #9 rule L2: the visual order of a line, given the resolved level of each of its
    characters (after rule L1) in logical order. Entry `j` of the result is the logical index
    of the character drawn `j`-th from the left. -/
def l2Order (levels : List Nat) : List Nat :=
  (passes (lowestOdd (minLevel levels)) (maxLevel levels) (indexed 0 levels)).map Prod.snd

theorem indexed_snd : ∀ (i : Nat) (l : List Nat), (indexed i l).map Prod.snd = List.range' i l.length
  | _, [] => rfl
  | i, _ :: xs => congrArg (List.cons i) (indexed_snd (i + 1) xs)

theorem passes_perm (lo : Nat) : ∀ (hi : Nat) (l : List (Nat × Nat)), List.Perm (passes lo hi l) l
  | 0, l => perm_refl l
  | hi + 1, l => by
      show List.Perm (cond (passRuns lo (hi + 1)) _ _) l
      cases passRuns lo (hi + 1) with
      | true => exact .trans (passes_perm lo hi _) (revRuns_perm _ l [])
      | false => exact perm_refl l

/-- Rule L2 is a permutation: every character of the line is drawn exactly once. -/
theorem l2_perm (levels : List Nat) : List.Perm (l2Order levels) (List.range' 0 levels.length) := by
  have h := perm_map Prod.snd (passes_perm (lowestOdd (minLevel levels)) (maxLevel levels)
    (indexed 0 levels))
  rw [indexed_snd] at h
  exact h

/-! #### Even levels: the identity -/

theorem two_mul_ne_odd : ∀ (a b : Nat), 2 * a ≠ 2 * b + 1
  | 0, b, h => Nat.noConfusion (show Nat.succ (2 * b) = Nat.zero from h.symm)
  | a + 1, 0, h => by
      rw [Nat.mul_succ] at h
      exact Nat.noConfusion (Nat.succ.inj h)
  | a + 1, b + 1, h => by
      rw [Nat.mul_succ, Nat.mul_succ] at h
      exact two_mul_ne_odd a b (Nat.succ.inj (Nat.succ.inj h))

theorem even_of_mod (e : Nat) (h : e % 2 = 0) : e = 2 * (e / 2) := by
  have hd := Arith.div_add_mod e 2 (by decide)
  rw [h, Nat.add_zero] at hd
  exact hd.symm

theorem ble_false_of_lt {a b : Nat} (h : b < a) : Nat.ble a b = false := by
  cases hb : Nat.ble a b with
  | false => rfl
  | true => exact absurd (Nat.lt_of_lt_of_le h (Nat.le_of_ble_eq_true hb)) (Nat.lt_irrefl b)

/-- On an even level, the passes for an odd level and the even level above it agree. -/
theorem ble_odd_even (k e : Nat) (he : e % 2 = 0) :
    Nat.ble (2 * k + 1) e = Nat.ble (2 * k + 1 + 1) e := by
  cases Nat.lt_or_ge e (2 * k + 1 + 1) with
  | inl hlt =>
      rw [ble_false_of_lt hlt]
      cases Nat.lt_or_ge e (2 * k + 1) with
      | inl h2 => exact ble_false_of_lt h2
      | inr h2 =>
          have heq : e = 2 * k + 1 := Nat.le_antisymm (Nat.le_of_lt_succ hlt) h2
          rw [even_of_mod e he] at heq
          exact absurd heq (two_mul_ne_odd _ _)
  | inr hge =>
      rw [Nat.ble_eq_true_of_le hge,
        Nat.ble_eq_true_of_le (Nat.le_trans (Nat.le_succ (2 * k + 1)) hge)]

def EvenLevels (l : List (Nat × Nat)) : Prop := All (fun x : Nat × Nat => x.1 % 2 = 0) l

theorem pass_pair_cancel (k : Nat) (l : List (Nat × Nat)) (h : EvenLevels l) :
    pass (2 * k + 1) (pass (2 * k + 1 + 1) l) = l := by
  have hE : EvenLevels (pass (2 * k + 1 + 1) l) := revRuns_all _ l [] True.intro h
  have hc : ∀ m : List (Nat × Nat), EvenLevels m →
      All (fun x : Nat × Nat => inPass (2 * k + 1) x.1 = inPass (2 * k + 1 + 1) x.1) m := by
    intro m
    induction m with
    | nil => intro _; exact True.intro
    | cons x xs ih => intro ⟨hx, hxs⟩; exact ⟨ble_odd_even k x.1 hx, ih hxs⟩
  show revRuns _ [] (pass (2 * k + 1 + 1) l) = l
  rw [revRuns_congr _ _ _ [] (hc _ hE)]
  exact revRuns_twice _ l

theorem passes_even_identity (b : Nat) :
    ∀ (a : Nat) (l : List (Nat × Nat)), EvenLevels l → passes (2 * b + 1) (2 * a) l = l
  | 0, _, _ => rfl
  | a + 1, l, h => by
      rw [Nat.mul_succ]
      show cond (passRuns (2 * b + 1) (2 * a + 1 + 1)) _ l = l
      cases h1 : passRuns (2 * b + 1) (2 * a + 1 + 1) with
      | false => rfl
      | true =>
          show cond (passRuns (2 * b + 1) (2 * a + 1)) _ _ = l
          cases h2 : passRuns (2 * b + 1) (2 * a + 1) with
          | true =>
              show passes _ (2 * a) (pass (2 * a + 1) (pass (2 * a + 1 + 1) l)) = l
              rw [pass_pair_cancel a l h]
              exact passes_even_identity b a l h
          | false =>
              exfalso
              have hle := Nat.le_of_ble_eq_true h1
              cases Nat.lt_or_ge (2 * a + 1) (2 * b + 1) with
              | inl hlt =>
                  have heq : 2 * b + 1 = 2 * (a + 1) :=
                    Nat.le_antisymm hle (Nat.succ_le_of_lt hlt)
                  exact two_mul_ne_odd (a + 1) b heq.symm
              | inr hge =>
                  have h3 : passRuns (2 * b + 1) (2 * a + 1) = true := Nat.ble_eq_true_of_le hge
                  rw [h2] at h3
                  exact Bool.noConfusion h3

theorem maxFrom_even (m : Nat) (hm : m % 2 = 0) :
    ∀ (l : List Nat), All (fun x => x % 2 = 0) l → maxFrom m l % 2 = 0 := by
  intro l
  induction l generalizing m with
  | nil => intro _; exact hm
  | cons y ys ih =>
      intro ⟨hy, hys⟩
      show maxFrom (cond (Nat.ble y m) m y) ys % 2 = 0
      cases Nat.ble y m with
      | true => exact ih m hm hys
      | false => exact ih y hy hys

theorem minFrom_even (m : Nat) (hm : m % 2 = 0) :
    ∀ (l : List Nat), All (fun x => x % 2 = 0) l → minFrom m l % 2 = 0 := by
  intro l
  induction l generalizing m with
  | nil => intro _; exact hm
  | cons y ys ih =>
      intro ⟨hy, hys⟩
      show minFrom (cond (Nat.ble m y) m y) ys % 2 = 0
      cases Nat.ble m y with
      | true => exact ih m hm hys
      | false => exact ih y hy hys

theorem indexed_even : ∀ (i : Nat) (l : List Nat), All (fun x => x % 2 = 0) l →
    EvenLevels (indexed i l)
  | _, [], _ => True.intro
  | i, _ :: xs, ⟨hx, hxs⟩ => ⟨hx, indexed_even (i + 1) xs hxs⟩

/-- Rule L2 is the identity on a line whose levels are all even (left to right): the
    reversals of each odd level and the even level above it cancel. -/
theorem l2_all_even_identity (levels : List Nat) (h : ∀ x, x ∈ levels → x % 2 = 0) :
    l2Order levels = List.range' 0 levels.length := by
  have hall := all_of_mem levels h
  have hmax : maxLevel levels % 2 = 0 := by
    cases levels with
    | nil => rfl
    | cons x xs => exact maxFrom_even x hall.1 xs hall.2
  have hmin : minLevel levels % 2 = 0 := by
    cases levels with
    | nil => rfl
    | cons x xs => exact minFrom_even x hall.1 xs hall.2
  have hlo : lowestOdd (minLevel levels) = 2 * (minLevel levels / 2) + 1 := by
    unfold lowestOdd isRtl
    rw [hmin]
    show minLevel levels + 1 = _
    rw [← even_of_mod _ hmin]
  unfold l2Order
  rw [hlo, even_of_mod _ hmax,
    passes_even_identity _ _ _ (indexed_even 0 levels hall), indexed_snd]

theorem isRtl_false_even (x : Nat) (h : isRtl x = false) : x % 2 = 0 := by
  have hlt : x % 2 < 2 := Nat.mod_lt x (by decide)
  cases Nat.lt_or_ge (x % 2) 1 with
  | inl h0 => exact Nat.eq_zero_of_le_zero (Nat.le_of_lt_succ h0)
  | inr h1 =>
      have heq : x % 2 = 1 := Nat.le_antisymm (Nat.le_of_lt_succ hlt) h1
      unfold isRtl at h
      rw [heq] at h
      exact Bool.noConfusion h

/-- The shortcut for a line with no right-to-left level: drawing it in logical order is
    rule L2. -/
theorem l2_no_rtl_identity (levels : List Nat) (h : ∀ x, x ∈ levels → isRtl x = false) :
    l2Order levels = List.range' 0 levels.length :=
  l2_all_even_identity levels (fun x hx => isRtl_false_even x (h x hx))

/-- UAX #9 3.4 examples: a right-to-left run inside left-to-right text is reversed; a
    left-to-right number (level 2) inside a right-to-left run keeps its own order while the run
    around it is reversed; a right-to-left paragraph of levels 1 is reversed whole. -/
theorem l2_examples :
    l2Order [0, 0, 1, 1, 1, 0] = [0, 1, 4, 3, 2, 5] ∧
    l2Order [0, 1, 2, 2, 1, 0] = [0, 4, 2, 3, 1, 5] ∧
    l2Order [1, 1, 1] = [2, 1, 0] ∧
    l2Order [2, 2, 2] = [0, 1, 2] ∧
    l2Order [] = [] :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩


/-! ### White space (CSS Text 3 section 3 and 4.1) -/

/-- The values of `white-space` (CSS Text 3 section 3). -/
inductive WhiteSpace where
  | normal | pre | nowrap | preWrap | preLine | breakSpaces

/-- The `u8` code the kernels take. -/
def WhiteSpace.code : WhiteSpace → Nat
  | .normal => 0 | .pre => 1 | .nowrap => 2 | .preWrap => 3 | .preLine => 4 | .breakSpaces => 5

/-- "Wrap lines" column of the table of CSS Text 3 section 3. -/
def WhiteSpace.wraps : WhiteSpace → Bool
  | .normal => true | .pre => false | .nowrap => false
  | .preWrap => true | .preLine => true | .breakSpaces => true

/-- "Spaces and tabs" column: whether they collapse. -/
def WhiteSpace.collapses : WhiteSpace → Bool
  | .normal => true | .pre => false | .nowrap => true
  | .preWrap => false | .preLine => true | .breakSpaces => false

/-- "Spaces at end of line" column: whether preserved spaces at the end of a line hang (or, when
    they collapse, are removed: either way they take no room on the line). Only `break-spaces`
    keeps them as ordinary content that wraps. -/
def WhiteSpace.endSpacesHang : WhiteSpace → Bool
  | .normal => true | .pre => true | .nowrap => true
  | .preWrap => true | .preLine => true | .breakSpaces => false

/-- The `white-space` value a kernel code names; an unknown code is the initial value. -/
def WhiteSpace.ofCode : Nat → WhiteSpace
  | 1 => .pre | 2 => .nowrap | 3 => .preWrap | 4 => .preLine | 5 => .breakSpaces
  | _ => .normal

theorem WhiteSpace.ofCode_code : ∀ ws : WhiteSpace, WhiteSpace.ofCode ws.code = ws
  | .normal => rfl | .pre => rfl | .nowrap => rfl
  | .preWrap => rfl | .preLine => rfl | .breakSpaces => rfl

/-- CSS Text 3 section 4: the document white space characters, the only ones `white-space`
    processing collapses or turns into space atoms: U+0020 SPACE, U+0009 TAB, and the segment
    breaks U+000A and U+000D. -/
def docWhiteSpace (c : Nat) : Bool :=
  Nat.beq c 0x20 || Nat.beq c 0x09 || Nat.beq c 0x0A || Nat.beq c 0x0D

/-- A soft wrap opportunity exists where UAX #14 allows a break and the `white-space` value
    that governs that point (CSS Text 3 section 5.1: the box containing a character that
    disappears at the break, such as a space; otherwise the nearest common ancestor of the two
    characters) wraps lines. -/
def softWrap (ws : WhiteSpace) (uax14 : Bool) : Bool := ws.wraps && uax14

/-- No-break spaces are not white space: U+00A0 NO-BREAK SPACE, U+2007 FIGURE SPACE and
    U+202F NARROW NO-BREAK SPACE never collapse, never become a space atom, and so never end a
    word (UAX #14 class GL). Nor does U+3000 IDEOGRAPHIC SPACE or U+000C FORM FEED. -/
theorem nbsp_not_white_space :
    docWhiteSpace 0xA0 = false ∧ docWhiteSpace 0x2007 = false ∧
    docWhiteSpace 0x202F = false ∧ docWhiteSpace 0x3000 = false ∧
    docWhiteSpace 0x0C = false := ⟨rfl, rfl, rfl, rfl, rfl⟩

theorem docWhiteSpace_cases :
    docWhiteSpace 0x20 = true ∧ docWhiteSpace 0x09 = true ∧
    docWhiteSpace 0x0A = true ∧ docWhiteSpace 0x0D = true := ⟨rfl, rfl, rfl, rfl⟩

/-- `nowrap` and `pre` never yield a soft wrap opportunity, whatever UAX #14 allows. -/
theorem no_wrap_no_opportunity (uax14 : Bool) :
    softWrap .nowrap uax14 = false ∧ softWrap .pre uax14 = false := ⟨rfl, rfl⟩

/-- Where lines wrap, the opportunities are exactly those of UAX #14. -/
theorem wrap_opportunity_uax14 (ws : WhiteSpace) (uax14 : Bool) (h : ws.wraps = true) :
    softWrap ws uax14 = uax14 := by
  unfold softWrap
  rw [h]
  rfl

/-- `pre-line` collapses spaces and tabs; `pre-wrap` and `break-spaces` preserve them. -/
theorem pre_line_collapses :
    WhiteSpace.preLine.collapses = true ∧ WhiteSpace.preWrap.collapses = false ∧
    WhiteSpace.breakSpaces.collapses = false ∧ WhiteSpace.breakSpaces.endSpacesHang = false :=
  ⟨rfl, rfl, rfl, rfl⟩

/-! ### Line breaking: first fit over soft wrap opportunities -/

/-- An atom of an inline formatting context, in logical order: a piece of a word, a space, or
    an atomic inline. `w` is its advance, `opp` whether there is a soft wrap opportunity
    between it and the atom before it, `hang` whether it is a space that hangs (takes no room)
    at the end of a line. -/
structure Atom where
  w : Nat
  opp : Bool
  hang : Bool

def sumW : List Atom → Nat
  | [] => 0
  | a :: as => a.w + sumW as

/-- The atoms after the head of a segment that still belong to it: up to the next
    opportunity. -/
def contOf : List Atom → List Atom
  | [] => []
  | a :: as => cond a.opp [] (a :: contOf as)

/-- The segment that starts at the head of the list: the head, then every atom up to the next
    soft wrap opportunity. A line breaks only between segments. -/
def segOf : List Atom → List Atom
  | [] => []
  | a :: as => a :: contOf as

/-- A segment without its trailing hanging spaces. -/
def trimEnd : List Atom → List Atom
  | [] => []
  | a :: as => match trimEnd as with
    | [] => cond a.hang [] [a]
    | b :: bs => a :: b :: bs

/-- The room the segment starting at the head of the list takes when a line ends after it:
    its width without its trailing hanging spaces. -/
def segContent (l : List Atom) : Nat := sumW (trimEnd (segOf l))

/-- The decision before an atom: break when the line already holds something, the atom starts
    a segment (an opportunity precedes it), and that segment's content does not fit in the room
    left on the line. -/
def breakBefore (lineEmpty opp : Bool) (lineW segW avail : Nat) : Bool :=
  !lineEmpty && opp && Nat.blt avail (lineW + segW)

/-- The width of the line after an atom of width `w`, given the decision before it. -/
def advance (broke : Bool) (lineW w : Nat) : Nat := cond broke 0 lineW + w

/-- First-fit line breaking: one decision per atom, `true` where a new line starts. `lineEmpty`
    and `lineW` describe the line so far. -/
def fill (avail : Nat) : Bool → Nat → List Atom → List Bool
  | _, _, [] => []
  | e, lineW, a :: as =>
      let b := breakBefore e a.opp lineW (segContent (a :: as)) avail
      b :: fill avail false (advance b lineW a.w) as

/-- The breaks of a paragraph (a run of atoms between forced breaks) on lines `avail` wide. -/
def breakLines (avail : Nat) (atoms : List Atom) : List Bool := fill avail true 0 atoms

/-! #### What is impossible -/

/-- Each decision belongs to an atom, and a break precedes only an atom that follows a soft
    wrap opportunity. -/
def BreaksAt : List Atom → List Bool → Prop
  | [], bs => bs = []
  | _ :: _, [] => False
  | a :: as, b :: bs => (b = true → a.opp = true) ∧ BreaksAt as bs

theorem breakBefore_opp {e o : Bool} {lineW segW avail : Nat}
    (h : breakBefore e o lineW segW avail = true) : o = true := by
  cases o with
  | true => rfl
  | false => cases e <;> exact Bool.noConfusion h

theorem breakBefore_nonempty {o : Bool} {lineW segW avail : Nat} :
    breakBefore true o lineW segW avail = false := rfl

/-- A word is never broken: every break falls at a soft wrap opportunity, never between two
    atoms of one segment (the pieces of a word with no UAX #14 opportunity between them, or a
    word and the atoms glued to it). -/
theorem fill_breaks_at_opportunities (avail : Nat) :
    ∀ (atoms : List Atom) (e : Bool) (lineW : Nat), BreaksAt atoms (fill avail e lineW atoms)
  | [], _, _ => rfl
  | _ :: as, _, _ => ⟨breakBefore_opp, fill_breaks_at_opportunities avail as _ _⟩

/-- The first atom of a paragraph never breaks: no line is empty, and a segment wider than the
    line is set on a line of its own, overflowing it, instead of being broken. -/
theorem fill_first_never_breaks (avail : Nat) (a : Atom) (as : List Atom) :
    breakLines avail (a :: as) = false :: fill avail false a.w as := by
  show breakBefore true a.opp 0 _ avail :: fill avail false (advance false 0 a.w) as = _
  rw [breakBefore_nonempty]
  show false :: fill avail false (0 + a.w) as = false :: fill avail false a.w as
  rw [Nat.zero_add]

/-- A break happens before a segment exactly when the line holds something and the segment
    does not fit beside it: no line is broken while the next segment fits (first fit), and no
    segment is set on a line it overflows while a break is allowed before it. -/
theorem breakBefore_iff (opp : Bool) (lineW segW avail : Nat) (ho : opp = true) :
    (breakBefore false opp lineW segW avail = true ↔ avail < lineW + segW) := by
  subst ho
  show Nat.blt avail (lineW + segW) = true ↔ _
  exact ⟨Nat.le_of_ble_eq_true, Nat.ble_eq_true_of_le⟩

theorem fill_length (avail : Nat) :
    ∀ (atoms : List Atom) (e : Bool) (lineW : Nat), (fill avail e lineW atoms).length = atoms.length
  | [], _, _ => rfl
  | _ :: as, _, _ => congrArg Nat.succ (fill_length avail as _ _)

theorem contOf_le : ∀ (l : List Atom), sumW (contOf l) ≤ sumW l
  | [] => Nat.le_refl 0
  | a :: as => by
      show sumW (cond a.opp [] (a :: contOf as)) ≤ a.w + sumW as
      cases a.opp with
      | true => exact Nat.zero_le _
      | false => exact Nat.add_le_add_left (contOf_le as) a.w

theorem trimEnd_le : ∀ (l : List Atom), sumW (trimEnd l) ≤ sumW l
  | [] => Nat.le_refl 0
  | a :: as => by
      show sumW (match trimEnd as with
        | [] => cond a.hang [] [a]
        | b :: bs => a :: b :: bs) ≤ a.w + sumW as
      have ih := trimEnd_le as
      revert ih
      cases trimEnd as with
      | nil =>
          intro _
          cases a.hang with
          | true => exact Nat.zero_le _
          | false => exact Nat.add_le_add_left (Nat.zero_le _) a.w
      | cons b bs => intro ih; exact Nat.add_le_add_left ih a.w

theorem segContent_le (l : List Atom) : segContent l ≤ sumW l := by
  unfold segContent
  refine Nat.le_trans (trimEnd_le _) ?_
  cases l with
  | nil => exact Nat.le_refl 0
  | cons a as => exact Nat.add_le_add_left (contOf_le as) a.w

def allFalse : List Bool → Prop
  | [] => True
  | b :: bs => b = false ∧ allFalse bs

/-- A paragraph that fits on the line is never broken. -/
theorem fill_fits_no_break (avail : Nat) :
    ∀ (atoms : List Atom) (e : Bool) (lineW : Nat), lineW + sumW atoms ≤ avail →
      allFalse (fill avail e lineW atoms)
  | [], _, _, _ => True.intro
  | a :: as, e, lineW, h => by
      have hseg : lineW + segContent (a :: as) ≤ avail :=
        Nat.le_trans (Nat.add_le_add_left (segContent_le _) lineW) h
      have hb : breakBefore e a.opp lineW (segContent (a :: as)) avail = false := by
        cases hb : breakBefore e a.opp lineW (segContent (a :: as)) avail with
        | false => rfl
        | true =>
            have ho := breakBefore_opp hb
            cases e with
            | true => exact absurd hb (by rw [breakBefore_nonempty]; exact Bool.noConfusion)
            | false =>
                have hlt := (breakBefore_iff a.opp _ _ _ ho).mp hb
                exact absurd (Nat.lt_of_lt_of_le hlt hseg) (Nat.lt_irrefl avail)
      show breakBefore e a.opp lineW (segContent (a :: as)) avail = false ∧
        allFalse (fill avail false (advance (breakBefore e a.opp lineW
          (segContent (a :: as)) avail) lineW a.w) as)
      rw [hb]
      refine ⟨rfl, fill_fits_no_break avail as false _ ?_⟩
      show lineW + a.w + sumW as ≤ avail
      rw [Nat.add_assoc]
      exact h


/-- No segment that follows an opportunity is set on a line it overflows: when there is no
    break before it on a line that holds something, it fits beside what the line holds. -/
theorem segment_fits_without_break (lineW segW avail : Nat)
    (h : breakBefore false true lineW segW avail = false) : lineW + segW ≤ avail := by
  cases Nat.lt_or_ge avail (lineW + segW) with
  | inl hlt =>
      have hb := (breakBefore_iff true lineW segW avail rfl).mpr hlt
      rw [h] at hb
      exact Bool.noConfusion hb
  | inr hge => exact hge

/-- Examples, widths in pixels: on a 10px line, `aaaa bbbb cccc` (4px words, 1px spaces) breaks
    before `cccc`; the pieces `ab` + `cd` of one word with no opportunity between them, after a
    line holding 8px, go together to the next line instead of being split; a 15px word alone
    overflows its line without a break; and the trailing space of a segment takes no room when
    deciding whether the segment fits. -/
theorem fill_examples :
    breakLines 10 [⟨4, false, false⟩, ⟨1, false, true⟩, ⟨4, true, false⟩, ⟨1, false, true⟩,
      ⟨4, true, false⟩] = [false, false, false, false, true] ∧
    breakLines 10 [⟨7, false, false⟩, ⟨1, false, true⟩, ⟨1, true, false⟩,
      ⟨1, false, false⟩] = [false, false, false, false] ∧
    breakLines 10 [⟨7, false, false⟩, ⟨1, false, true⟩, ⟨2, true, false⟩,
      ⟨2, false, false⟩] = [false, false, true, false] ∧
    breakLines 10 [⟨15, false, false⟩] = [false] ∧
    breakLines 10 [⟨4, false, false⟩, ⟨1, false, true⟩, ⟨5, true, false⟩,
      ⟨1, false, true⟩] = [false, false, false, false] :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

/-! #### The segment width, right to left -/

/-- One step of the right-to-left scan of a segment: `rest` is the content width of the atoms
    after this one in the segment and whether they hold any atom that does not hang. -/
def segStep (w : Nat) (hang : Bool) (rest : Nat × Bool) : Nat × Bool :=
  cond rest.2 (w + rest.1, true) (cond hang (0, false) (w, true))

/-- The scan over the atoms after the head of a segment, stopping at the next opportunity. -/
def contState : List Atom → Nat × Bool
  | [] => (0, false)
  | b :: bs => cond b.opp (0, false) (segStep b.w b.hang (contState bs))

/-- The scan of the segment that starts at the head of the list. -/
def segState : List Atom → Nat × Bool
  | [] => (0, false)
  | a :: as => segStep a.w a.hang (contState as)

/-- What the scan computes for a run of atoms: its width without trailing hanging spaces, and
    whether anything is left once they are dropped. -/
def stateOf (l : List Atom) : Nat × Bool :=
  (sumW (trimEnd l), match trimEnd l with | [] => false | _ :: _ => true)

theorem stateOf_cons (a : Atom) (l : List Atom) :
    stateOf (a :: l) = segStep a.w a.hang (stateOf l) := by
  unfold stateOf
  show (sumW (match trimEnd l with
      | [] => cond a.hang [] [a]
      | b :: bs => a :: b :: bs),
    match (match trimEnd l with
      | [] => cond a.hang [] [a]
      | b :: bs => a :: b :: bs) with | [] => false | _ :: _ => true) = _
  cases trimEnd l with
  | nil => cases a.hang <;> rfl
  | cons b bs => rfl

theorem contState_eq : ∀ (l : List Atom), contState l = stateOf (contOf l)
  | [] => rfl
  | b :: bs => by
      show cond b.opp (0, false) (segStep b.w b.hang (contState bs)) =
        stateOf (cond b.opp [] (b :: contOf bs))
      cases b.opp with
      | true => rfl
      | false =>
          show segStep b.w b.hang (contState bs) = stateOf (b :: contOf bs)
          rw [stateOf_cons, contState_eq bs]

/-- The right-to-left scan computes the segment width the breaker needs. -/
theorem segState_content (l : List Atom) : (segState l).1 = segContent l := by
  cases l with
  | nil => rfl
  | cons a as =>
      show (segStep a.w a.hang (contState as)).1 = sumW (trimEnd (a :: contOf as))
      rw [contState_eq, ← stateOf_cons]
      rfl

/-! #### Widths in `u64`: saturation never changes a decision -/

/-- `x` saturated at `M` (the kernels use `M = 2^64 - 1`). -/
def sat (M x : Nat) : Nat := cond (Nat.ble x M) x M

theorem sat_of_le {M x : Nat} (h : x ≤ M) : sat M x = x := by
  unfold sat
  rw [Nat.ble_eq_true_of_le h]
  rfl

theorem sat_of_gt {M x : Nat} (h : M < x) : sat M x = M := by
  unfold sat
  rw [ble_false_of_lt h]
  rfl

theorem sat_le (M x : Nat) : sat M x ≤ M := by
  cases Nat.lt_or_ge M x with
  | inl h => rw [sat_of_gt h]; exact Nat.le_refl M
  | inr h => rw [sat_of_le h]; exact h

theorem sat_add_sat (M a b : Nat) : sat M (sat M a + b) = sat M (a + b) := by
  cases Nat.lt_or_ge M a with
  | inr h => rw [sat_of_le h]
  | inl h =>
      rw [sat_of_gt h, sat_of_gt (Nat.lt_of_lt_of_le h (Nat.le_add_right a b))]
      cases Nat.lt_or_ge M (M + b) with
      | inl h2 => exact sat_of_gt h2
      | inr h2 =>
          rw [sat_of_le h2]
          exact Nat.le_antisymm h2 (Nat.le_add_right M b)

theorem sat_add_sat' (M a b : Nat) : sat M (a + sat M b) = sat M (a + b) := by
  rw [Nat.add_comm a, Nat.add_comm a, sat_add_sat]

theorem blt_sat {M A : Nat} (hA : A < M) (L s : Nat) :
    Nat.blt A (sat M L + sat M s) = Nat.blt A (L + s) := by
  cases Nat.lt_or_ge M L with
  | inl hL =>
      have h1 : A < sat M L + sat M s := by
        rw [sat_of_gt hL]; exact Nat.lt_of_lt_of_le hA (Nat.le_add_right M _)
      have h2 : A < L + s :=
        Nat.lt_of_lt_of_le (Nat.lt_trans hA hL) (Nat.le_add_right L s)
      show Nat.ble (A + 1) _ = Nat.ble (A + 1) _
      rw [Nat.ble_eq_true_of_le h1, Nat.ble_eq_true_of_le h2]
  | inr hL =>
      rw [sat_of_le hL]
      cases Nat.lt_or_ge M s with
      | inl hs =>
          have h1 : A < L + sat M s := by
            rw [sat_of_gt hs]; exact Nat.lt_of_lt_of_le hA (Nat.le_add_left M L)
          have h2 : A < L + s :=
            Nat.lt_of_lt_of_le (Nat.lt_trans hA hs) (Nat.le_add_left s L)
          show Nat.ble (A + 1) _ = Nat.ble (A + 1) _
          rw [Nat.ble_eq_true_of_le h1, Nat.ble_eq_true_of_le h2]
      | inr hs => rw [sat_of_le hs]

/-- Saturated widths decide exactly as the true widths, on any line narrower than `M`. -/
theorem breakBefore_sat {M avail : Nat} (h : avail < M) (e o : Bool) (L s : Nat) :
    breakBefore e o (sat M L) (sat M s) avail = breakBefore e o L s avail := by
  unfold breakBefore
  rw [blt_sat h]

/-- The scan step with saturating additions. -/
def segStepSat (M w : Nat) (hang : Bool) (rest : Nat × Bool) : Nat × Bool :=
  cond rest.2 (sat M (w + rest.1), true) (cond hang (0, false) (sat M w, true))

def contStateSat (M : Nat) : List Atom → Nat × Bool
  | [] => (0, false)
  | b :: bs => cond b.opp (0, false) (segStepSat M b.w b.hang (contStateSat M bs))

def segStateSat (M : Nat) : List Atom → Nat × Bool
  | [] => (0, false)
  | a :: as => segStepSat M a.w a.hang (contStateSat M as)

theorem segStepSat_eq (M w : Nat) (hang : Bool) (r : Nat × Bool) :
    segStepSat M w hang (sat M r.1, r.2) = (sat M (segStep w hang r).1, (segStep w hang r).2) := by
  obtain ⟨n, seen⟩ := r
  cases seen with
  | true =>
      show (sat M (w + sat M n), true) = (sat M (w + n), true)
      rw [sat_add_sat']
  | false =>
      cases hang with
      | true =>
          show ((0 : Nat), false) = (sat M 0, false)
          rw [sat_of_le (Nat.zero_le M)]
      | false => rfl

theorem contStateSat_eq (M : Nat) : ∀ (l : List Atom),
    contStateSat M l = (sat M (contState l).1, (contState l).2)
  | [] => by
      show ((0 : Nat), false) = (sat M 0, false)
      rw [sat_of_le (Nat.zero_le M)]
  | b :: bs => by
      show cond b.opp (0, false) (segStepSat M b.w b.hang (contStateSat M bs)) =
        (sat M (cond b.opp (0, false) (segStep b.w b.hang (contState bs))).1,
         (cond b.opp (0, false) (segStep b.w b.hang (contState bs))).2)
      cases b.opp with
      | true =>
          show ((0 : Nat), false) = (sat M 0, false)
          rw [sat_of_le (Nat.zero_le M)]
      | false =>
          show segStepSat M b.w b.hang (contStateSat M bs) = _
          rw [contStateSat_eq M bs, segStepSat_eq]
          rfl

/-- The saturated scan computes the saturated segment width. -/
theorem segStateSat_content (M : Nat) (l : List Atom) :
    (segStateSat M l).1 = sat M (segContent l) := by
  rw [← segState_content]
  cases l with
  | nil => exact (sat_of_le (Nat.zero_le M)).symm
  | cons a as =>
      show (segStepSat M a.w a.hang (contStateSat M as)).1 = sat M (segStep a.w a.hang (contState as)).1
      rw [contStateSat_eq, segStepSat_eq]

/-- The breaker as shipped: segment widths from the saturated scan, line widths saturated. -/
def fillSat (M avail : Nat) : Bool → Nat → List Atom → List Bool
  | _, _, [] => []
  | e, lineW, a :: as =>
      let b := breakBefore e a.opp lineW (segStateSat M (a :: as)).1 avail
      b :: fillSat M avail false (sat M (advance b lineW a.w)) as

theorem fillSat_eq {M avail : Nat} (h : avail < M) :
    ∀ (atoms : List Atom) (e : Bool) (lineW : Nat),
      fillSat M avail e (sat M lineW) atoms = fill avail e lineW atoms
  | [], _, _ => rfl
  | a :: as, e, lineW => by
      show breakBefore e a.opp (sat M lineW) (segStateSat M (a :: as)).1 avail ::
          fillSat M avail false (sat M (advance (breakBefore e a.opp (sat M lineW)
            (segStateSat M (a :: as)).1 avail) (sat M lineW) a.w)) as =
        breakBefore e a.opp lineW (segContent (a :: as)) avail ::
          fill avail false (advance (breakBefore e a.opp lineW (segContent (a :: as)) avail)
            lineW a.w) as
      rw [segStateSat_content, breakBefore_sat h]
      cases breakBefore e a.opp lineW (segContent (a :: as)) avail with
      | true =>
          show _ :: fillSat M avail false (sat M (0 + a.w)) as = _ :: fill avail false (0 + a.w) as
          rw [fillSat_eq h as false]
      | false =>
          show _ :: fillSat M avail false (sat M (sat M lineW + a.w)) as =
            _ :: fill avail false (lineW + a.w) as
          rw [sat_add_sat, fillSat_eq h as false]

/-- On a line narrower than `M`, the saturated breaker breaks exactly where `breakLines`
    does. -/
theorem breakLines_sat {M avail : Nat} (h : avail < M) (atoms : List Atom) :
    fillSat M avail true 0 atoms = breakLines avail atoms := by
  have h0 : sat M 0 = 0 := sat_of_le (Nat.zero_le M)
  have := fillSat_eq h atoms true 0
  rw [h0] at this
  exact this

end Text

/-! ## CDP bindings: `Runtime.addBinding` and Playwright `page.exposeFunction` (G6)

`src/cdp/lifecycle.rs` (`runtime_add_binding`, `runtime_remove_binding`, `flush_page_events`)
answers the protocol, and `src/engine/cdp_hooks.rs` (`Engine::add_binding`,
`Engine::remove_binding`, `playwright_controller_call`, `is_binding`, `record_binding_call`)
keeps the page's bindings and routes page calls to them; `src/engine.rs` (`dom_typeof`,
`dom_call_tail`, `evaluate_once`) asks it. This section states what a binding is on the page
and where each page call goes, and as theorems what must never happen: a function-typed name
that a call does not reach (or a reachable one that is not function-typed), a
`Runtime.bindingCalled` for a name no client subscribed to, or for a call that is not exactly
one string, a `Runtime.removeBinding` that deletes the page function or un-exposes a
Playwright function, a binding scoped to another world showing in the main world, an exposed
call numbered with a `seq` that is outstanding or not counted from its own expose, a result
delivered twice or for a call never made, an exposed function or a context-scoped binding that
survives its document, and a call argument sent as a JSON value of another type.

Sources, each read as the rule it states:
* CDP `Runtime.addBinding` (js_protocol.json): "If executionContextId is empty, adds binding
  with the given name on the global objects of all inspected contexts, including those created
  later, bindings survive reloads. Binding function takes exactly one argument, this argument
  should be string, in case of any other input, function throws an exception. Each binding
  function call produces Runtime.bindingCalled notification." `name: string`.
  `executionContextId`: "the binding would only be exposed to the specified execution context
  ... This parameter is mutually exclusive with `executionContextName`."
  `executionContextName`: "the binding is exposed to the executionContext with matching name,
  even for contexts created after the binding is added."
* CDP `Runtime.removeBinding`: "This method does not remove binding function from global
  object but unsubscribes current runtime agent from Runtime.bindingCalled notifications."
* CDP `Runtime.bindingCalled`: `name`, `payload: string`, `executionContextId`: "Identifier of
  the context where the call was made."
* V8 `src/inspector/v8-runtime-agent-impl.cc`:
  - `addBinding(name, executionContextId, executionContextName)` answers Invalid params when
    both context parameters are given ("executionContextName is mutually exclusive with
    executionContextId", checked first) and for an id with no context ("Cannot find execution
    context with given executionContextId"); neither the binding name nor the context name is
    judged. A record by id is installed in that context only and is not persisted. A record
    without id is persisted (`globalBindings`, or `contextBindings[executionContextName]`) and
    installed in every live context it reaches (every context, or the contexts whose
    `humanReadableName` is the name).
  - `addBinding(context, name)` installs nothing when `m_activeBindings[name]` already holds
    the context; otherwise it sets the global to a new binding function and adds the context to
    `m_activeBindings[name]`.
  - `bindingCallback` throws "Invalid arguments: should be exactly one string." unless
    `info.Length() == 1 && info[0]->IsString()`; `bindingCalled` notifies only while
    `m_activeBindings` has the name.
  - `removeBinding(name)` drops the persisted records and `m_activeBindings[name]`, and leaves
    the global function.
  - `addBindings(context)` installs, in each new context, the global records and the records
    of its name.
  - The main world's context name is `""` (`Runtime.executionContextCreated`, `name`).
* JSON-RPC 2.0 5.1: -32602 is "Invalid params" (a missing or mistyped parameter included).
* Playwright 1.61.1 `BindingsController` (`bindingsControllerSource`): `addBinding(name)` sets
  `globalThis[name]` to a function that takes `seq = ++data.lastSeq` (`lastSeq` starts at 0 on
  every `addBinding`), keeps `{resolve, reject}` under `seq`, and calls
  `globalThis.__playwright__binding__(JSON.stringify({name, seq, serializedArgs}))`;
  `removeBinding(name)` drops the record and runs `delete globalThis[name]`;
  `deliverBindingResult({name, seq, ...})` settles and deletes the callback of `seq` (and
  throws a `TypeError` when there is none). `PageBinding.createInitScript` installs the
  controller; `crPage` sends `Runtime.addBinding({name: "__playwright__binding__"})`.
* Playwright `serializeAsCallArgument` (`utilityScriptSerializers`): strings, booleans and
  numbers other than NaN, Infinity, -Infinity and -0 are sent as themselves; `undefined` and
  symbols as `{v: "undefined"}`, `null` as `{v: "null"}`, the four special numbers as
  `{v: "NaN"}`, `{v: "Infinity"}`, `{v: "-Infinity"}`, `{v: "-0"}`; a bigint as `{bi}`, an
  array as `{a, id}`, an object as `{o, id}`; a function is not serialized (`undefined`, which
  `JSON.stringify` writes as `null` in the array). `parseEvaluationResultValue` on the client
  inverts each form.

Deliberate readings:
* Names (binding names and world names) are codes (`Nat`); world name 0 is `""`, the main
  world's. Every string is a valid binding name, the empty one included.
* The page model is the main world: what page script sees. `slot n` is what the main world's
  global `n` holds as far as bindings go: nothing (`none`), a V8 binding function (`cdp`) or a
  controller function (`exposed`); the last install wins. `sub n` is "`m_activeBindings` has
  `n`" (the client is subscribed), `inMain n` is "`m_activeBindings[n]` holds the main
  context", `keep n` is "a persisted record of `n` reaches a new main world". Other worlds
  (Playwright and Puppeteer utility worlds) are not page script: `other` says whether a live
  context other than the main one receives the record.
* `__playwright__binding__` (the carrier) is a parameter. Exposing the carrier itself is
  refused (every exposed call would then call itself).
* A page call to `n` carries its argument count and whether its first argument is a string.
  `notBinding` hands the call back to the engine's ordinary call path; the routes that throw
  are `invalidArgs` (V8's message) and `noCarrier` (a `TypeError`: the carrier is not a
  function). An exposed call takes its `seq` and is outstanding before the carrier is called,
  as in the controller, whether or not the carrier then throws or is unsubscribed.
* The page-side promise of an exposed call is out of scope (the engine has no promises); its
  `(name, seq)` record is in scope: `deliverBindingResult` succeeds exactly for an outstanding
  pair, once. `Runtime.disable` (which drops the persisted records) is out of scope.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its function here. The maps (`sub`, `inMain`,
`keep`, `slot`, `seq`, `pending`) stay in Rust and are updated exactly as `addBinding`,
`removeBinding`, `expose`, `unexpose`, `newDocument`, `afterCall` and `deliver` below.
* `binding_add_decision(well_typed: bool, has_ctx_id: bool, ctx_found: bool, ctx_is_main:
  bool, has_ctx_name: bool, ctx_name_is_main: bool, already_in_main: bool) -> u8` is
  `addCode` (`addCode_spec`): 0 accept and install in the main world, 1 accept without a main
  world install, 2 malformed, 3 exclusive, 4 unknown context.
* `binding_call_route(slot: u8, argc: u32, first_is_string: bool, subscribed: bool,
  carrier_slot: u8, carrier_subscribed: bool) -> u8` is `routeCode` with `Slot.code` and
  `Route.code` (`routeCode_spec`); a call with more than `u32::MAX` arguments is passed as
  `u32::MAX`, which routes as any count other than 1.
* `binding_arg_form(kind: u8) -> u8` is `argFormCode` with `JsKind.code` and `Form.code`
  (`argFormCode_spec`).
-/

namespace Binding

/-! ### Scopes and contexts -/

/-- Where a `Runtime.addBinding` record puts its function. -/
inductive Scope where
  /-- No context parameter: every context of the target, including later ones. -/
  | all
  /-- `executionContextName`: the contexts with this name, including later ones. -/
  | named (world : Nat)
  /-- `executionContextId`: that one context. -/
  | context (id : Nat)

/-- An execution context: its id and its name. -/
structure Ctx where
  id : Nat
  name : Nat

/-- The main world: its context name is `""` (code 0). -/
def mainCtx (mainId : Nat) : Ctx := ⟨mainId, 0⟩

/-- Whether a record reaches a context. -/
def visible : Scope → Ctx → Bool
  | .all, _ => true
  | .named w, c => decide (w = c.name)
  | .context i, c => decide (i = c.id)

/-- Whether a record is persisted for the main world of every later document: a global record
    or a record by the main world's name. A record by id is not persisted. -/
def keepsMain : Scope → Bool
  | .all => true
  | .named w => decide (w = 0)
  | .context _ => false

/-! ### `Runtime.addBinding` parameters -/

/-- The parameters of one `Runtime.addBinding`: whether every present parameter has its
    declared type (`name` a string, present; `executionContextId` an integer;
    `executionContextName` a string), and the two optional context parameters. -/
structure AddParams where
  wellTyped : Bool
  ctxId : Option Nat
  ctxName : Option Nat

/-- The answer to `Runtime.addBinding`. Every refusal is -32602 Invalid params. -/
inductive AddOutcome where
  | accept (s : Scope)
  | malformed
  | exclusive
  | unknownContext

/-- V8's order: parameter types, then exclusivity, then the context id. `known` says which
    context ids are live on the target. -/
def addDecision (known : Nat → Bool) (p : AddParams) : AddOutcome :=
  match p.wellTyped, p.ctxId, p.ctxName with
  | false, _, _ => .malformed
  | true, some _, some _ => .exclusive
  | true, some i, none =>
      match known i with
      | true => .accept (.context i)
      | false => .unknownContext
  | true, none, some w => .accept (.named w)
  | true, none, none => .accept .all

/-- Whether an accepted record installs a function in the main world now: it reaches the main
    world and the main context does not already have the name active. -/
def installCode (reachesMain alreadyInMain : Bool) : Nat :=
  match reachesMain, alreadyInMain with
  | true, false => 0
  | true, true => 1
  | false, _ => 1

/-- `binding_add_decision`. -/
def addCode (wellTyped hasId found isMain hasName nameIsMain alreadyInMain : Bool) : Nat :=
  match wellTyped, hasId, hasName with
  | false, _, _ => 2
  | true, true, true => 3
  | true, true, false =>
      match found with
      | false => 4
      | true => installCode isMain alreadyInMain
  | true, false, true => installCode nameIsMain alreadyInMain
  | true, false, false => installCode true alreadyInMain

/-- The kernel's answer for an outcome, judged against the main world. -/
def addOutcomeCode (mainId : Nat) (alreadyInMain : Bool) : AddOutcome → Nat
  | .accept s => installCode (visible s (mainCtx mainId)) alreadyInMain
  | .malformed => 2
  | .exclusive => 3
  | .unknownContext => 4

/-- The kernel inputs read off the parameters: whether the id names a live context, whether
    it is the main world's, and whether the name is the main world's (`""`). -/
def idFound (known : Nat → Bool) : Option Nat → Bool
  | some i => known i
  | none => false

def idIsMain (mainId : Nat) : Option Nat → Bool
  | some i => decide (i = mainId)
  | none => false

def nameIsMain : Option Nat → Bool
  | some w => decide (w = 0)
  | none => false

/-! ### The page -/

/-- `upd f n v` is `f` with `n` mapped to `v`. -/
def upd {α : Type} (f : Nat → α) (n : Nat) (v : α) : Nat → α :=
  fun m => if m = n then v else f m

theorem upd_same {α : Type} (f : Nat → α) (n : Nat) (v : α) : upd f n v n = v :=
  if_pos rfl

theorem upd_other {α : Type} (f : Nat → α) {n m : Nat} (v : α) (h : m ≠ n) :
    upd f n v m = f m :=
  if_neg h

/-- What the main world's global `n` holds, as far as bindings go. -/
inductive Slot where
  | none
  | cdp
  | exposed

/-- The bindings of one page. -/
structure Page where
  /-- `m_activeBindings` has the name: calls to its V8 functions are notified. -/
  sub : Nat → Bool
  /-- `m_activeBindings[name]` holds the main context. -/
  inMain : Nat → Bool
  /-- A persisted record of the name reaches the main world of a new document. -/
  keep : Nat → Bool
  /-- The main world's global functions. -/
  slot : Nat → Slot
  /-- The controller's `lastSeq` of each exposed name. -/
  seq : Nat → Nat
  /-- The controller's outstanding calls `(name, seq)`. -/
  pending : Nat → Nat → Bool

/-- `Runtime.addBinding` accepted with scope `s`; `other` says whether a live context other
    than the main one receives it. The main world gets a new function only when the scope
    reaches it and its context does not already have the name active. -/
def addBinding (mainId : Nat) (other : Bool) (p : Page) (n : Nat) (s : Scope) : Page :=
  { sub := upd p.sub n (p.sub n || visible s (mainCtx mainId) || other)
    inMain := upd p.inMain n (p.inMain n || visible s (mainCtx mainId))
    keep := upd p.keep n (p.keep n || keepsMain s)
    slot :=
      match visible s (mainCtx mainId), p.inMain n with
      | true, false => upd p.slot n .cdp
      | true, true => p.slot
      | false, _ => p.slot
    seq := p.seq
    pending := p.pending }

/-- `Runtime.removeBinding`: the subscription and the records go, the function stays. -/
def removeBinding (p : Page) (n : Nat) : Page :=
  { sub := upd p.sub n false, inMain := upd p.inMain n false, keep := upd p.keep n false,
    slot := p.slot, seq := p.seq, pending := p.pending }

/-- The controller's `addBinding(n)`: a fresh function and a fresh record (`lastSeq = 0`, no
    outstanding call). Exposing the carrier is refused. -/
def expose (carrier : Nat) (p : Page) (n : Nat) : Option Page :=
  match decide (n = carrier) with
  | true => none
  | false =>
      some { sub := p.sub, inMain := p.inMain, keep := p.keep, slot := upd p.slot n .exposed,
             seq := upd p.seq n 0, pending := upd p.pending n (fun _ => false) }

/-- The controller's `removeBinding(n)`: `delete globalThis[n]` and the record goes. The
    agent's state is not the controller's to touch. -/
def unexpose (p : Page) (n : Nat) : Page :=
  { sub := p.sub, inMain := p.inMain, keep := p.keep, slot := upd p.slot n .none, seq := p.seq,
    pending := upd p.pending n (fun _ => false) }

/-- What a new document's main world holds for a name. -/
def reinstall (keep : Bool) : Slot :=
  match keep with
  | true => .cdp
  | false => .none

/-- A new document (navigation, reload, `setContent`): a new main context and global object.
    The persisted records are installed (`addBindings`); controller functions and their
    records are gone until the controller exposes them again. -/
def newDocument (p : Page) : Page :=
  { sub := fun n => p.sub n || p.keep n, inMain := p.keep, keep := p.keep,
    slot := fun n => reinstall (p.keep n), seq := fun _ => 0, pending := fun _ _ => false }

/-- `typeof n` is `"function"`. -/
def isFunction (p : Page) (n : Nat) : Bool :=
  match p.slot n with
  | .none => false
  | .cdp => true
  | .exposed => true

/-! ### Calls -/

/-- Where one page call goes. -/
inductive Route where
  /-- Not a binding: the engine's ordinary call path. -/
  | notBinding
  /-- `Runtime.bindingCalled {name: n, payload: <the string>}`. -/
  | emit
  /-- A binding function with no subscription: returns `undefined`, no notification. -/
  | silent
  /-- Throws "Invalid arguments: should be exactly one string." -/
  | invalidArgs
  /-- `Runtime.bindingCalled {name: carrier, payload: {name: n, seq, serializedArgs}}`. -/
  | wire
  /-- An exposed call whose carrier has no subscription: outstanding, no notification. -/
  | wireSilent
  /-- An exposed call with no carrier function: throws a `TypeError`. -/
  | noCarrier

/-- A call to a V8 binding function. -/
def cdpRoute (argc : Nat) (firstStr subscribed : Bool) : Route :=
  match decide (argc = 1) && firstStr with
  | true =>
      match subscribed with
      | true => .emit
      | false => .silent
  | false => .invalidArgs

/-- A call to a controller function: the controller calls the carrier with one string. -/
def wireRoute (carrierSlot : Slot) (carrierSubscribed : Bool) : Route :=
  match carrierSlot, carrierSubscribed with
  | .cdp, true => .wire
  | .cdp, false => .wireSilent
  | .none, _ => .noCarrier
  | .exposed, _ => .noCarrier

def routeOf (slot : Slot) (argc : Nat) (firstStr subscribed : Bool) (carrierSlot : Slot)
    (carrierSubscribed : Bool) : Route :=
  match slot with
  | .none => .notBinding
  | .cdp => cdpRoute argc firstStr subscribed
  | .exposed => wireRoute carrierSlot carrierSubscribed

/-- Where page code's call `n(args)` goes. -/
def route (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool) : Route :=
  routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier)

/-- An exposed call: the next `seq`, outstanding. -/
def callStep (p : Page) (n : Nat) : Page :=
  { sub := p.sub, inMain := p.inMain, keep := p.keep, slot := p.slot,
    seq := upd p.seq n (p.seq n + 1),
    pending := upd p.pending n (upd (p.pending n) (p.seq n + 1) true) }

/-- The page after a call to `n`. -/
def afterCall (p : Page) (n : Nat) : Page :=
  match p.slot n with
  | .exposed => callStep p n
  | .none => p
  | .cdp => p

/-- The `Runtime.bindingCalled` a call produces: on `n` itself with the one string argument
    as payload (`direct`), or on the carrier with the wire message of `n` and `seq`. -/
inductive Event where
  | direct (name : Nat)
  | wire (name seq : Nat)

def eventOf (n s : Nat) : Route → Option Event
  | .notBinding => none
  | .emit => some (.direct n)
  | .silent => none
  | .invalidArgs => none
  | .wire => some (.wire n s)
  | .wireSilent => none
  | .noCarrier => none

def emitted (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool) : Option Event :=
  eventOf n (p.seq n + 1) (route carrier p n argc firstStr)

/-- Whether the call throws in the page. -/
def Route.throws : Route → Bool
  | .notBinding => false
  | .emit => false
  | .silent => false
  | .invalidArgs => true
  | .wire => false
  | .wireSilent => false
  | .noCarrier => true

/-- The controller's `deliverBindingResult({name: n, seq: s, ...})`: settles an outstanding
    call once; anything else is a `TypeError` (`none`). -/
def deliver (p : Page) (n s : Nat) : Option Page :=
  match p.pending n s with
  | true =>
      some { sub := p.sub, inMain := p.inMain, keep := p.keep, slot := p.slot, seq := p.seq,
             pending := upd p.pending n (upd (p.pending n) s false) }
  | false => none

/-- Every outstanding call of a name has a `seq` already taken. -/
def Fresh (p : Page) : Prop :=
  ∀ n s, p.pending n s = true → s ≤ p.seq n

/-- `k` calls to `n`. -/
def callTimes (p : Page) (n : Nat) : Nat → Page
  | 0 => p
  | k + 1 => afterCall (callTimes p n k) n

/-! ### Call arguments of an exposed function -/

/-- The JavaScript value kinds an exposed call can pass. -/
inductive JsKind where
  | undef
  | null
  | bool
  /-- A finite number other than `-0`. -/
  | num
  | nan
  | posInf
  | negInf
  | negZero
  | str
  | bigint
  | symbol
  | array
  | object
  | function

/-- The wire form of one argument in `serializedArgs`. -/
inductive Form where
  | rawString
  | rawNumber
  | rawBool
  | vUndefined
  | vNull
  | vNaN
  | vInfinity
  | vNegInfinity
  | vNegZero
  | bigint
  | array
  | object
  | jsonNull

/-- `serializeAsCallArgument`, by kind (arrays and objects recurse on their elements). -/
def argForm : JsKind → Form
  | .undef => .vUndefined
  | .null => .vNull
  | .bool => .rawBool
  | .num => .rawNumber
  | .nan => .vNaN
  | .posInf => .vInfinity
  | .negInf => .vNegInfinity
  | .negZero => .vNegZero
  | .str => .rawString
  | .bigint => .bigint
  | .symbol => .vUndefined
  | .array => .array
  | .object => .object
  | .function => .jsonNull

/-! ### Codes for the kernels -/

def Slot.code : Slot → Nat
  | .none => 0
  | .cdp => 1
  | .exposed => 2

/-- Any code other than 1 and 2 is no binding. -/
def Slot.ofCode : Nat → Slot
  | 1 => .cdp
  | 2 => .exposed
  | _ => .none

def Route.code : Route → Nat
  | .notBinding => 0
  | .emit => 1
  | .silent => 2
  | .invalidArgs => 3
  | .wire => 4
  | .wireSilent => 5
  | .noCarrier => 6

/-- `binding_call_route`. -/
def routeCode (slot argc : Nat) (firstStr subscribed : Bool) (carrierSlot : Nat)
    (carrierSubscribed : Bool) : Nat :=
  (routeOf (Slot.ofCode slot) argc firstStr subscribed (Slot.ofCode carrierSlot)
    carrierSubscribed).code

def JsKind.code : JsKind → Nat
  | .undef => 0
  | .null => 1
  | .bool => 2
  | .num => 3
  | .nan => 4
  | .posInf => 5
  | .negInf => 6
  | .negZero => 7
  | .str => 8
  | .bigint => 9
  | .symbol => 10
  | .array => 11
  | .object => 12
  | .function => 13

/-- Codes from 14 up are not kinds; they read as `undefined`. -/
def JsKind.ofCode : Nat → JsKind
  | 0 => .undef
  | 1 => .null
  | 2 => .bool
  | 3 => .num
  | 4 => .nan
  | 5 => .posInf
  | 6 => .negInf
  | 7 => .negZero
  | 8 => .str
  | 9 => .bigint
  | 10 => .symbol
  | 11 => .array
  | 12 => .object
  | 13 => .function
  | _ => .undef

def Form.code : Form → Nat
  | .rawString => 0
  | .rawNumber => 1
  | .rawBool => 2
  | .vUndefined => 3
  | .vNull => 4
  | .vNaN => 5
  | .vInfinity => 6
  | .vNegInfinity => 7
  | .vNegZero => 8
  | .bigint => 9
  | .array => 10
  | .object => 11
  | .jsonNull => 12

/-- `binding_arg_form`. -/
def argFormCode (kind : Nat) : Nat :=
  (argForm (JsKind.ofCode kind)).code

/-! ### The kernels' codes are the functions above -/

theorem Slot.ofCode_code : ∀ s : Slot, Slot.ofCode s.code = s
  | .none => rfl
  | .cdp => rfl
  | .exposed => rfl

theorem JsKind.ofCode_code : ∀ k : JsKind, JsKind.ofCode k.code = k
  | .undef => rfl
  | .null => rfl
  | .bool => rfl
  | .num => rfl
  | .nan => rfl
  | .posInf => rfl
  | .negInf => rfl
  | .negZero => rfl
  | .str => rfl
  | .bigint => rfl
  | .symbol => rfl
  | .array => rfl
  | .object => rfl
  | .function => rfl

theorem routeCode_spec (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool) :
    routeCode (p.slot n).code argc firstStr (p.sub n) (p.slot carrier).code (p.sub carrier) =
      (route carrier p n argc firstStr).code := by
  show (routeOf (Slot.ofCode (p.slot n).code) argc firstStr (p.sub n)
    (Slot.ofCode (p.slot carrier).code) (p.sub carrier)).code = _
  rw [Slot.ofCode_code, Slot.ofCode_code]
  rfl

theorem argFormCode_spec (k : JsKind) : argFormCode k.code = (argForm k).code := by
  show (argForm (JsKind.ofCode k.code)).code = _
  rw [JsKind.ofCode_code]

theorem addCode_spec (known : Nat → Bool) (mainId : Nat) (alreadyInMain : Bool)
    (p : AddParams) :
    addCode p.wellTyped p.ctxId.isSome (idFound known p.ctxId) (idIsMain mainId p.ctxId)
      p.ctxName.isSome (nameIsMain p.ctxName) alreadyInMain =
      addOutcomeCode mainId alreadyInMain (addDecision known p) := by
  cases p with
  | mk wt ci cn =>
    cases wt with
    | false => rfl
    | true =>
      cases ci with
      | some i =>
        cases cn with
        | some w => rfl
        | none =>
          show (match known i with
              | false => 4
              | true => installCode (decide (i = mainId)) alreadyInMain) =
            addOutcomeCode mainId alreadyInMain (match known i with
              | true => .accept (.context i)
              | false => .unknownContext)
          cases known i <;> rfl
      | none =>
        cases cn with
        | none => rfl
        | some w => rfl

/-! ### What is impossible: `Runtime.addBinding` parameters -/

/-- Both context parameters are refused. -/
theorem add_exclusive_refused (known : Nat → Bool) (i w : Nat) :
    addDecision known ⟨true, some i, some w⟩ = .exclusive := rfl

/-- An unknown context id is refused, never widened to every context. -/
theorem add_unknown_context_refused (known : Nat → Bool) (i : Nat) (h : known i = false) :
    addDecision known ⟨true, some i, none⟩ = .unknownContext := by
  show (match known i with
    | true => AddOutcome.accept (.context i)
    | false => .unknownContext) = _
  rw [h]

/-- A mistyped or missing parameter is refused. -/
theorem add_malformed_refused (known : Nat → Bool) (ci cn : Option Nat) :
    addDecision known ⟨false, ci, cn⟩ = .malformed := rfl

/-- With no context parameter the binding is accepted for every context; the name is never
    judged (`addDecision` does not see it), the empty name included. -/
theorem add_unscoped_accepted (known : Nat → Bool) :
    addDecision known ⟨true, none, none⟩ = .accept .all := rfl

/-- A context name is accepted as given; it reaches the main world exactly when it is the
    main world's name `""`. -/
theorem add_named_main_iff (known : Nat → Bool) (w mainId : Nat) :
    addDecision known ⟨true, none, some w⟩ = .accept (.named w) ∧
      (visible (.named w) (mainCtx mainId) = true ↔ w = 0) :=
  ⟨rfl, fun h => of_decide_eq_true h, fun h => decide_eq_true h⟩

/-- A context-scoped binding reaches the main world exactly when it names the main context. -/
theorem add_context_main_iff (i mainId : Nat) :
    visible (.context i) (mainCtx mainId) = true ↔ i = mainId :=
  ⟨fun h => of_decide_eq_true h, fun h => decide_eq_true h⟩

/-! ### What is impossible: calls -/

theorem cdpRoute_ne_notBinding (argc : Nat) (firstStr subscribed : Bool) :
    cdpRoute argc firstStr subscribed ≠ .notBinding := by
  unfold cdpRoute
  cases decide (argc = 1) && firstStr with
  | true =>
    cases subscribed with
    | true => exact fun h => Route.noConfusion h
    | false => exact fun h => Route.noConfusion h
  | false => exact fun h => Route.noConfusion h

theorem wireRoute_ne_notBinding (carrierSlot : Slot) (carrierSubscribed : Bool) :
    wireRoute carrierSlot carrierSubscribed ≠ .notBinding := by
  unfold wireRoute
  cases carrierSlot with
  | none => exact fun h => Route.noConfusion h
  | exposed => exact fun h => Route.noConfusion h
  | cdp =>
    cases carrierSubscribed with
    | true => exact fun h => Route.noConfusion h
    | false => exact fun h => Route.noConfusion h

/-- `typeof n` and a call to `n` agree: a call reaches a binding route exactly when `n` is
    function-typed. -/
theorem route_notBinding_iff (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool) :
    route carrier p n argc firstStr = .notBinding ↔ isFunction p n = false := by
  show routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier) =
      .notBinding ↔
    (match p.slot n with
      | .none => false
      | .cdp => true
      | .exposed => true) = false
  cases p.slot n with
  | none => exact ⟨fun _ => rfl, fun _ => rfl⟩
  | cdp =>
    exact ⟨fun h => absurd h (cdpRoute_ne_notBinding _ _ _), fun h => Bool.noConfusion h⟩
  | exposed =>
    exact ⟨fun h => absurd h (wireRoute_ne_notBinding _ _), fun h => Bool.noConfusion h⟩

theorem eventOf_direct {n s m : Nat} :
    ∀ {r : Route}, eventOf n s r = some (.direct m) → r = .emit ∧ m = n
  | .notBinding, h => by cases h
  | .emit, h => by cases h; exact ⟨rfl, rfl⟩
  | .silent, h => by cases h
  | .invalidArgs, h => by cases h
  | .wire, h => by cases h
  | .wireSilent, h => by cases h
  | .noCarrier, h => by cases h

theorem eventOf_wire {n s m t : Nat} :
    ∀ {r : Route}, eventOf n s r = some (.wire m t) → r = .wire ∧ m = n ∧ t = s
  | .notBinding, h => by cases h
  | .emit, h => by cases h
  | .silent, h => by cases h
  | .invalidArgs, h => by cases h
  | .wire, h => by cases h; exact ⟨rfl, rfl, rfl⟩
  | .wireSilent, h => by cases h
  | .noCarrier, h => by cases h

theorem cdpRoute_emit {argc : Nat} {firstStr subscribed : Bool}
    (h : cdpRoute argc firstStr subscribed = .emit) :
    argc = 1 ∧ firstStr = true ∧ subscribed = true := by
  unfold cdpRoute at h
  cases ha : decide (argc = 1) with
  | false =>
    rw [ha] at h
    cases h
  | true =>
    rw [ha] at h
    cases firstStr with
    | false => cases h
    | true =>
      cases subscribed with
      | false => cases h
      | true => exact ⟨of_decide_eq_true ha, rfl, rfl⟩

theorem cdpRoute_ne_wire (argc : Nat) (firstStr subscribed : Bool) :
    cdpRoute argc firstStr subscribed ≠ .wire := by
  unfold cdpRoute
  cases decide (argc = 1) && firstStr with
  | true =>
    cases subscribed with
    | true => exact fun h => Route.noConfusion h
    | false => exact fun h => Route.noConfusion h
  | false => exact fun h => Route.noConfusion h

theorem wireRoute_wire {carrierSlot : Slot} {carrierSubscribed : Bool}
    (h : wireRoute carrierSlot carrierSubscribed = .wire) :
    carrierSlot = .cdp ∧ carrierSubscribed = true := by
  cases carrierSlot with
  | none => cases h
  | exposed => cases h
  | cdp =>
    cases carrierSubscribed with
    | false => cases h
    | true => exact ⟨rfl, rfl⟩

theorem wireRoute_ne_emit (carrierSlot : Slot) (carrierSubscribed : Bool) :
    wireRoute carrierSlot carrierSubscribed ≠ .emit := by
  unfold wireRoute
  cases carrierSlot with
  | none => exact fun h => Route.noConfusion h
  | exposed => exact fun h => Route.noConfusion h
  | cdp =>
    cases carrierSubscribed with
    | true => exact fun h => Route.noConfusion h
    | false => exact fun h => Route.noConfusion h

/-- A call notifies on its own name only from a subscribed V8 binding function called with
    exactly one string. -/
theorem route_emit (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool)
    (h : route carrier p n argc firstStr = .emit) :
    p.slot n = .cdp ∧ p.sub n = true ∧ argc = 1 ∧ firstStr = true := by
  change routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier) = .emit
    at h
  revert h
  cases p.slot n with
  | none => exact fun h => Route.noConfusion h
  | exposed => exact fun h => absurd h (wireRoute_ne_emit _ _)
  | cdp =>
    intro h
    have hc := cdpRoute_emit h
    exact ⟨rfl, hc.2.2, hc.1, hc.2.1⟩

/-- A call notifies on the carrier only from a controller function while the carrier is a
    subscribed V8 binding function. -/
theorem route_wire (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool)
    (h : route carrier p n argc firstStr = .wire) :
    p.slot n = .exposed ∧ p.slot carrier = .cdp ∧ p.sub carrier = true := by
  change routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier) = .wire
    at h
  revert h
  cases p.slot n with
  | none => exact fun h => Route.noConfusion h
  | cdp => exact fun h => absurd h (cdpRoute_ne_wire _ _ _)
  | exposed =>
    intro h
    have hc := wireRoute_wire h
    exact ⟨rfl, hc.1, hc.2⟩

/-- A direct notification is for the called name, a V8 binding function the client is
    subscribed to, called with exactly one string. -/
theorem direct_event_requires (carrier : Nat) (p : Page) (n argc m : Nat) (firstStr : Bool)
    (h : emitted carrier p n argc firstStr = some (.direct m)) :
    m = n ∧ p.slot n = .cdp ∧ p.sub n = true ∧ argc = 1 ∧ firstStr = true :=
  have he := eventOf_direct h
  ⟨he.2, route_emit carrier p n argc firstStr he.1⟩

/-- A V8 binding function called with anything but exactly one string throws, and nothing
    is notified. -/
theorem cdp_bad_args_throw (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool)
    (hs : p.slot n = .cdp) (hbad : ¬ (argc = 1 ∧ firstStr = true)) :
    route carrier p n argc firstStr = .invalidArgs := by
  show routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier) = _
  rw [hs]
  show cdpRoute argc firstStr (p.sub n) = _
  unfold cdpRoute
  cases ha : decide (argc = 1) with
  | false => rfl
  | true =>
    cases hf : firstStr with
    | false => rfl
    | true => exact absurd ⟨of_decide_eq_true ha, hf⟩ hbad

/-- A call that throws notifies nothing. -/
theorem throws_no_event (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool)
    (h : (route carrier p n argc firstStr).throws = true) :
    emitted carrier p n argc firstStr = none := by
  unfold emitted
  revert h
  cases route carrier p n argc firstStr with
  | notBinding => exact fun _ => rfl
  | emit => exact fun h => Bool.noConfusion h
  | silent => exact fun _ => rfl
  | invalidArgs => exact fun _ => rfl
  | wire => exact fun h => Bool.noConfusion h
  | wireSilent => exact fun _ => rfl
  | noCarrier => exact fun _ => rfl

/-- An exposed call notifies only through a subscribed carrier function, and its message
    names the called function and its own `seq`. -/
theorem wire_event_requires (carrier : Nat) (p : Page) (n argc m s : Nat) (firstStr : Bool)
    (h : emitted carrier p n argc firstStr = some (.wire m s)) :
    m = n ∧ s = p.seq n + 1 ∧ p.slot n = .exposed ∧ p.slot carrier = .cdp ∧
      p.sub carrier = true :=
  have he := eventOf_wire h
  have hr := route_wire carrier p n argc firstStr he.1
  ⟨he.2.1, he.2.2, hr.1, hr.2.1, hr.2.2⟩

/-- An exposed call with no carrier function throws. -/
theorem wire_without_carrier_throws (carrier : Nat) (p : Page) (n argc : Nat)
    (firstStr : Bool) (hs : p.slot n = .exposed) (hc : p.slot carrier = .none) :
    route carrier p n argc firstStr = .noCarrier := by
  show routeOf (p.slot n) argc firstStr (p.sub n) (p.slot carrier) (p.sub carrier) = _
  rw [hs, hc]
  rfl

/-! ### What is impossible: adding and removing -/

/-- A record that reaches the main world, for a name the main context does not have active,
    installs a V8 function there, subscribed. -/
theorem addBinding_installs (mainId : Nat) (other : Bool) (p : Page) (n : Nat) (s : Scope)
    (hv : visible s (mainCtx mainId) = true) (hm : p.inMain n = false) :
    (addBinding mainId other p n s).slot n = .cdp ∧
      (addBinding mainId other p n s).sub n = true := by
  constructor
  · show (match visible s (mainCtx mainId), p.inMain n with
      | true, false => upd p.slot n .cdp
      | true, true => p.slot
      | false, _ => p.slot) n = .cdp
    rw [hv, hm]
    exact upd_same _ _ _
  · show upd p.sub n (p.sub n || visible s (mainCtx mainId) || other) n = true
    rw [upd_same, hv, Bool.or_true]
    cases other <;> rfl

/-- V8 installs nothing in a context that already has the name active: the main world's
    global is left as it is. -/
theorem addBinding_no_reinstall (mainId : Nat) (other : Bool) (p : Page) (n : Nat) (s : Scope)
    (hm : p.inMain n = true) : (addBinding mainId other p n s).slot = p.slot := by
  show (match visible s (mainCtx mainId), p.inMain n with
    | true, false => upd p.slot n .cdp
    | true, true => p.slot
    | false, _ => p.slot) = p.slot
  rw [hm]
  cases visible s (mainCtx mainId) <;> rfl

/-- A record that does not reach the main world (another world's name, another context's id)
    never changes the main world. -/
theorem addBinding_hidden (mainId : Nat) (other : Bool) (p : Page) (n : Nat) (s : Scope)
    (hv : visible s (mainCtx mainId) = false) :
    (addBinding mainId other p n s).slot = p.slot := by
  show (match visible s (mainCtx mainId), p.inMain n with
    | true, false => upd p.slot n .cdp
    | true, true => p.slot
    | false, _ => p.slot) = p.slot
  rw [hv]

/-- `Runtime.removeBinding` never changes what is function-typed. -/
theorem removeBinding_keeps_function (p : Page) (m n : Nat) :
    isFunction (removeBinding p m) n = isFunction p n := rfl

/-- `Runtime.removeBinding` never touches a page function, a controller function included. -/
theorem removeBinding_keeps_slots (p : Page) (m : Nat) : (removeBinding p m).slot = p.slot :=
  rfl

/-- After `Runtime.removeBinding n`, a well-formed call to the V8 function `n` returns
    silently: it neither throws nor notifies. -/
theorem removeBinding_silences (carrier : Nat) (p : Page) (n : Nat) (hs : p.slot n = .cdp) :
    route carrier (removeBinding p n) n 1 true = .silent := by
  show routeOf (p.slot n) 1 true (upd p.sub n false n) (p.slot carrier)
    (upd p.sub n false carrier) = _
  rw [hs, upd_same]
  rfl

/-- After `Runtime.removeBinding` of the carrier, no exposed call notifies. -/
theorem removeBinding_carrier_silences (carrier : Nat) (p : Page) (n argc s : Nat)
    (firstStr : Bool) :
    emitted carrier (removeBinding p carrier) n argc firstStr ≠ some (.wire n s) := by
  intro h
  have h2 : upd p.sub carrier false carrier = true :=
    (wire_event_requires carrier (removeBinding p carrier) n argc n s firstStr h).2.2.2.2
  rw [upd_same] at h2
  exact Bool.noConfusion h2

/-- Adding a removed binding again installs a new function in the main world. -/
theorem readd_installs (mainId : Nat) (other : Bool) (p : Page) (n : Nat) :
    (addBinding mainId other (removeBinding p n) n .all).slot n = .cdp :=
  (addBinding_installs mainId other (removeBinding p n) n .all rfl (upd_same _ _ _)).1

/-- The controller's `removeBinding(n)` deletes the page function: `n` is no longer
    function-typed and a call to it is no binding call. -/
theorem unexpose_removes_function (carrier : Nat) (p : Page) (n argc : Nat) (firstStr : Bool) :
    isFunction (unexpose p n) n = false ∧
      route carrier (unexpose p n) n argc firstStr = .notBinding := by
  have hs : (unexpose p n).slot n = .none := upd_same p.slot n .none
  have hf : isFunction (unexpose p n) n = false := by
    show (match (unexpose p n).slot n with
      | .none => false
      | .cdp => true
      | .exposed => true) = false
    rw [hs]
  exact ⟨hf, (route_notBinding_iff carrier (unexpose p n) n argc firstStr).mpr hf⟩

/-- The controller never touches the agent's subscriptions or records. -/
theorem unexpose_keeps_agent (p : Page) (n : Nat) :
    (unexpose p n).sub = p.sub ∧ (unexpose p n).inMain = p.inMain ∧
      (unexpose p n).keep = p.keep :=
  ⟨rfl, rfl, rfl⟩

/-- After the controller's `removeBinding(n)`, no result of `n` can be delivered. -/
theorem unexpose_no_delivery (p : Page) (n s : Nat) : deliver (unexpose p n) n s = none := by
  show (match upd p.pending n (fun _ => false) n s with
    | true => _
    | false => none) = none
  rw [upd_same]

/-! ### What is impossible: exposing and numbering -/

/-- The carrier is never exposed. -/
theorem expose_carrier_refused (carrier : Nat) (p : Page) : expose carrier p carrier = none := by
  show (match decide (carrier = carrier) with
    | true => none
    | false => _) = none
  rw [decide_eq_true rfl]

/-- Exposing any other name is accepted, whether or not the carrier exists yet: a missing
    carrier is a `TypeError` of the call (`wire_without_carrier_throws`), not of the expose. -/
theorem expose_accepts (carrier : Nat) (p : Page) (n : Nat) (h : n ≠ carrier) :
    (expose carrier p n).isSome = true := by
  unfold expose
  rw [decide_eq_false h]
  rfl

/-- An exposed name is function-typed and its numbering starts again. -/
theorem expose_fresh (carrier : Nat) (p q : Page) (n : Nat) (h : expose carrier p n = some q) :
    q.slot n = .exposed ∧ q.seq n = 0 ∧ (∀ s, q.pending n s = false) := by
  unfold expose at h
  cases hd : decide (n = carrier) with
  | true =>
    rw [hd] at h
    cases h
  | false =>
    rw [hd] at h
    cases h
    exact ⟨upd_same _ _ _, upd_same _ _ _, fun s => by
      show upd p.pending n (fun _ => false) n s = false
      rw [upd_same]⟩

/-- Exposing a name leaves the carrier function and the agent's state as they were. -/
theorem expose_keeps_carrier (carrier : Nat) (p q : Page) (n : Nat)
    (h : expose carrier p n = some q) : q.slot carrier = p.slot carrier ∧ q.sub = p.sub := by
  unfold expose at h
  cases hd : decide (n = carrier) with
  | true =>
    rw [hd] at h
    cases h
  | false =>
    rw [hd] at h
    cases h
    have hne : carrier ≠ n := fun e => Bool.noConfusion ((decide_eq_true e.symm).symm.trans hd)
    exact ⟨upd_other _ _ hne, rfl⟩

theorem afterCall_exposed (p : Page) (n : Nat) (h : p.slot n = .exposed) :
    afterCall p n = callStep p n := by
  unfold afterCall
  rw [h]

theorem afterCall_other (p : Page) (n : Nat) (h : p.slot n ≠ .exposed) : afterCall p n = p := by
  unfold afterCall
  cases hs : p.slot n with
  | none => rfl
  | cdp => rfl
  | exposed => exact absurd hs h

theorem afterCall_slot (p : Page) (n : Nat) : (afterCall p n).slot = p.slot := by
  cases hs : p.slot n with
  | exposed => rw [afterCall_exposed p n hs]; rfl
  | none => rw [afterCall_other p n (fun e => Slot.noConfusion (hs.symm.trans e))]
  | cdp => rw [afterCall_other p n (fun e => Slot.noConfusion (hs.symm.trans e))]

/-- The `k`-th call to an exposed function since it was exposed is numbered `k`. -/
theorem seq_counts (carrier : Nat) (p q : Page) (n : Nat) (h : expose carrier p n = some q) :
    ∀ k, (callTimes q n k).seq n = k ∧ (callTimes q n k).slot n = .exposed
  | 0 => ⟨(expose_fresh carrier p q n h).2.1, (expose_fresh carrier p q n h).1⟩
  | k + 1 => by
    have ih := seq_counts carrier p q n h k
    show (afterCall (callTimes q n k) n).seq n = k + 1 ∧
      (afterCall (callTimes q n k) n).slot n = .exposed
    rw [afterCall_exposed _ n ih.2]
    refine ⟨?_, ih.2⟩
    show upd (callTimes q n k).seq n ((callTimes q n k).seq n + 1) n = k + 1
    rw [upd_same, ih.1]

/-- The wire message of the `(k+1)`-th call since the expose carries `seq = k + 1`. -/
theorem wire_event_numbered (carrier : Nat) (p q : Page) (n k argc : Nat) (firstStr : Bool)
    (h : expose carrier p n = some q) (m s : Nat)
    (he : emitted carrier (callTimes q n k) n argc firstStr = some (.wire m s)) :
    m = n ∧ s = k + 1 := by
  have hw := wire_event_requires carrier _ n argc m s firstStr he
  rw [(seq_counts carrier p q n h k).1] at hw
  exact ⟨hw.1, hw.2.1⟩

/-! ### What is impossible: outstanding calls -/

theorem fresh_afterCall (p : Page) (n : Nat) (hp : Fresh p) : Fresh (afterCall p n) := by
  cases hs : p.slot n with
  | none => rw [afterCall_other p n (fun e => Slot.noConfusion (hs.symm.trans e))]; exact hp
  | cdp => rw [afterCall_other p n (fun e => Slot.noConfusion (hs.symm.trans e))]; exact hp
  | exposed =>
    rw [afterCall_exposed p n hs]
    intro m s hm
    show s ≤ upd p.seq n (p.seq n + 1) m
    change upd p.pending n (upd (p.pending n) (p.seq n + 1) true) m s = true at hm
    by_cases hmn : m = n
    · rw [hmn, upd_same] at hm
      rw [hmn, upd_same]
      by_cases hsn : s = p.seq n + 1
      · rw [hsn]
        exact Nat.le_refl _
      · rw [upd_other _ _ hsn] at hm
        exact Nat.le_succ_of_le (hp n s hm)
    · rw [upd_other _ _ hmn] at hm
      rw [upd_other _ _ hmn]
      exact hp m s hm

theorem fresh_deliver (p q : Page) (n s : Nat) (hp : Fresh p) (h : deliver p n s = some q) :
    Fresh q := by
  unfold deliver at h
  cases hd : p.pending n s with
  | false =>
    rw [hd] at h
    cases h
  | true =>
    rw [hd] at h
    cases h
    intro m t hm
    change upd p.pending n (upd (p.pending n) s false) m t = true at hm
    show t ≤ p.seq m
    by_cases hmn : m = n
    · rw [hmn, upd_same] at hm
      rw [hmn]
      by_cases hts : t = s
      · rw [hts, upd_same] at hm
        exact Bool.noConfusion hm
      · rw [upd_other _ _ hts] at hm
        exact hp n t hm
    · rw [upd_other _ _ hmn] at hm
      exact hp m t hm

theorem fresh_expose (carrier : Nat) (p q : Page) (n : Nat) (hp : Fresh p)
    (h : expose carrier p n = some q) : Fresh q := by
  unfold expose at h
  cases hd : decide (n = carrier) with
  | true =>
    rw [hd] at h
    cases h
  | false =>
    rw [hd] at h
    cases h
    intro m t hm
    change upd p.pending n (fun _ => false) m t = true at hm
    show t ≤ upd p.seq n 0 m
    by_cases hmn : m = n
    · rw [hmn, upd_same] at hm
      exact Bool.noConfusion hm
    · rw [upd_other _ _ hmn] at hm
      rw [upd_other _ _ hmn]
      exact hp m t hm

theorem fresh_unexpose (p : Page) (n : Nat) (hp : Fresh p) : Fresh (unexpose p n) := by
  intro m t hm
  change upd p.pending n (fun _ => false) m t = true at hm
  show t ≤ p.seq m
  by_cases hmn : m = n
  · rw [hmn, upd_same] at hm
    exact Bool.noConfusion hm
  · rw [upd_other _ _ hmn] at hm
    exact hp m t hm

theorem fresh_addBinding (mainId : Nat) (other : Bool) (p : Page) (n : Nat) (s : Scope)
    (hp : Fresh p) : Fresh (addBinding mainId other p n s) := hp

theorem fresh_removeBinding (p : Page) (n : Nat) (hp : Fresh p) : Fresh (removeBinding p n) :=
  hp

theorem fresh_newDocument (p : Page) : Fresh (newDocument p) :=
  fun _ _ h => Bool.noConfusion h

/-- An exposed call never takes a `seq` that is still outstanding. -/
theorem call_seq_not_outstanding (p : Page) (n : Nat) (hp : Fresh p) :
    p.pending n (p.seq n + 1) = false := by
  cases h : p.pending n (p.seq n + 1) with
  | false => rfl
  | true => exact absurd (hp n _ h) (Nat.not_succ_le_self _)

/-- A result is delivered exactly for an outstanding call. -/
theorem deliver_some_iff (p : Page) (n s : Nat) :
    (deliver p n s).isSome = p.pending n s := by
  unfold deliver
  cases p.pending n s <;> rfl

/-- A result is never delivered twice. -/
theorem deliver_once (p q : Page) (n s : Nat) (h : deliver p n s = some q) :
    deliver q n s = none := by
  unfold deliver at h
  cases hd : p.pending n s with
  | false =>
    rw [hd] at h
    cases h
  | true =>
    rw [hd] at h
    cases h
    show (match upd p.pending n (upd (p.pending n) s false) n s with
      | true => _
      | false => none) = none
    rw [upd_same, upd_same]

/-! ### What is impossible: documents -/

/-- A new document has no controller function until the controller exposes it again. -/
theorem newDocument_no_exposed (p : Page) (n : Nat) : (newDocument p).slot n ≠ .exposed := by
  show reinstall (p.keep n) ≠ .exposed
  cases p.keep n with
  | true => exact fun h => Slot.noConfusion h
  | false => exact fun h => Slot.noConfusion h

/-- A persisted binding is a subscribed V8 function in the new document's main world. -/
theorem newDocument_keeps (p : Page) (n : Nat) (h : p.keep n = true) :
    (newDocument p).slot n = .cdp ∧ (newDocument p).sub n = true := by
  constructor
  · show reinstall (p.keep n) = _
    rw [h]
    rfl
  · show (p.sub n || p.keep n) = true
    rw [h, Bool.or_true]

/-- Anything not persisted is gone from the new document's main world. -/
theorem newDocument_drops (p : Page) (n : Nat) (h : p.keep n = false) :
    (newDocument p).slot n = .none := by
  show reinstall (p.keep n) = _
  rw [h]
  rfl

/-- A removed binding does not come back with a new document. -/
theorem newDocument_drops_removed (p : Page) (n : Nat) :
    (newDocument (removeBinding p n)).slot n = .none :=
  newDocument_drops (removeBinding p n) n (upd_same _ _ _)

/-- A record by context id never reaches a later document. -/
theorem newDocument_drops_context (mainId : Nat) (other : Bool) (p : Page) (n i : Nat) :
    (newDocument (addBinding mainId other p n (.context i))).slot n =
      (newDocument p).slot n := by
  show reinstall (upd p.keep n (p.keep n || false) n) = reinstall (p.keep n)
  rw [upd_same, Bool.or_false]

/-- An unscoped binding survives every later document. -/
theorem newDocument_keeps_unscoped (mainId : Nat) (other : Bool) (p : Page) (n : Nat) :
    (newDocument (addBinding mainId other p n .all)).slot n = .cdp := by
  refine (newDocument_keeps _ n ?_).1
  show upd p.keep n (p.keep n || true) n = true
  rw [upd_same, Bool.or_true]

/-- A new document numbers exposed calls from the start and has no outstanding call. -/
theorem newDocument_resets (p : Page) (n s : Nat) :
    (newDocument p).seq n = 0 ∧ (newDocument p).pending n s = false :=
  ⟨rfl, rfl⟩

/-! ### What is impossible: arguments -/

/-- Only a string is sent as a JSON string, so the client reads back the same string. -/
theorem argForm_string_iff (k : JsKind) : argForm k = .rawString ↔ k = .str := by
  cases k <;> first
    | exact ⟨fun _ => rfl, fun _ => rfl⟩
    | exact ⟨fun h => Form.noConfusion h, fun h => JsKind.noConfusion h⟩

/-- Only a finite number other than `-0` is sent as a JSON number. -/
theorem argForm_number_iff (k : JsKind) : argForm k = .rawNumber ↔ k = .num := by
  cases k <;> first
    | exact ⟨fun _ => rfl, fun _ => rfl⟩
    | exact ⟨fun h => Form.noConfusion h, fun h => JsKind.noConfusion h⟩

/-- Only a boolean is sent as a JSON boolean. -/
theorem argForm_bool_iff (k : JsKind) : argForm k = .rawBool ↔ k = .bool := by
  cases k <;> first
    | exact ⟨fun _ => rfl, fun _ => rfl⟩
    | exact ⟨fun h => Form.noConfusion h, fun h => JsKind.noConfusion h⟩

/-- The kinds JSON has no value for are tagged, never sent as a string, number or boolean. -/
theorem argForm_special_tagged :
    argForm .undef = .vUndefined ∧ argForm .null = .vNull ∧ argForm .nan = .vNaN ∧
      argForm .posInf = .vInfinity ∧ argForm .negInf = .vNegInfinity ∧
      argForm .negZero = .vNegZero ∧ argForm .symbol = .vUndefined :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### The Playwright battery, step by step -/

/-- `page.exposeFunction('wfAdd', ...)` then `window.wfAdd("x", "y")`: the carrier is an
    unscoped binding, `wfAdd` is function-typed, and the first call notifies on the carrier
    with `seq` 1. -/
theorem binding_examples (mainId carrier wfAdd : Nat) (other : Bool) (p q : Page)
    (hc0 : p.inMain carrier = false)
    (hq : expose carrier (addBinding mainId other p carrier .all) wfAdd = some q) :
    isFunction q wfAdd = true ∧ emitted carrier q wfAdd 2 true = some (.wire wfAdd 1) := by
  have hf := expose_fresh carrier _ q wfAdd hq
  have hk := expose_keeps_carrier carrier _ q wfAdd hq
  have ha := addBinding_installs mainId other p carrier .all rfl hc0
  have hc : q.slot carrier = .cdp := hk.1.trans ha.1
  have hr : q.sub carrier = true := by
    rw [hk.2]
    exact ha.2
  refine ⟨?_, ?_⟩
  · show (match q.slot wfAdd with
      | .none => false
      | .cdp => true
      | .exposed => true) = true
    rw [hf.1]
  · show eventOf wfAdd (q.seq wfAdd + 1) (routeOf (q.slot wfAdd) 2 true (q.sub wfAdd)
      (q.slot carrier) (q.sub carrier)) = _
    rw [hf.1, hf.2.1, hc, hr]
    rfl

end Binding

/-! ## CDP held methods: domain events, paused targets, focus, downloads, cache, metrics, issues (G5)

`src/cdp/caps.rs` lists `Page.enable`, `Log.enable`, `Runtime.runIfWaitingForDebugger`,
`Emulation.setFocusEmulationEnabled`, `Browser.setDownloadBehavior` and
`Network.setCacheDisabled` as acknowledged no-ops and refuses `Performance.enable` and
`Audits.enable`; `src/cdp/dispatch.rs` answers them, `src/cdp/session.rs` keeps the enabled
domains, `src/cdp/lifecycle.rs` (`emit_load_events`, `emit_lifecycle`) and `src/cdp/page.rs`
(`run_navigation`) emit the navigation events, `src/cdp/target.rs` (`set_auto_attach`,
`target_create`, `emit_attached`) creates and announces targets, `src/cdp/cookies.rs`
(`parse_set_cookie`, `CookieJar::set`) stores cookies, and `src/http_cache/fetcher.rs`
(`CachingFetcher`) is the HTTP cache. This section states what each of the eight methods must
do, and as theorems what must never happen: a Page, lifecycle or Runtime event delivered to a
session that did not enable its domain; a navigation event out of the protocol's order; one
session's enable changing what another session receives; a target created paused that commits
a document or runs before `Runtime.runIfWaitingForDebugger`, or one released twice; a page
without focus emulation that reports focus while another page holds it, a focus or blur event
when the effective focus did not change; a download written without a directory, written
under `deny` or `default`, written under a name that leaves the directory, reported completed
when its body is short, or reported after it ended; a download that commits a document; a
cache-disabled request answered or revalidated from the cache; an entry streamed twice in one
enabled period, streamed while disabled, or dropped from the replay; a console API call or an
uncaught exception sent as a `Log` entry; a mixed-content request that is neither upgraded nor
blocked; and a `SameSite=None` cookie without `Secure` (or a `Secure` cookie from an insecure
origin) that is stored.

Sources, each read as the rule it states:
* CDP `Page.enable`: "Enables page domain notifications." `Page.setLifecycleEventsEnabled`:
  "Controls whether page will emit lifecycle events." `Page.lifecycleEvent`: "Fired for top
  level page lifecycle events such as navigation, load, paint, etc." `Page.frameNavigated`,
  `Page.domContentEventFired`, `Page.loadEventFired`, `Page.frameStartedLoading`,
  `Page.frameStoppedLoading` are Page domain events. `Runtime.enable`: "Enables reporting of
  execution contexts creation by means of `executionContextCreated` event."
* Chromium `third_party/blink/renderer/core/inspector/inspector_page_agent.cc`: Page events
  reach only an enabled agent (`enable` adds it to the instrumenting agents); `LifecycleEvent`
  returns unless `lifecycle_events_enabled_`; `DomContentLoadedEventFired` sends
  `domContentEventFired` and then the `DOMContentLoaded` lifecycle event, `LoadEventFired`
  sends `loadEventFired` and then `load`; `setLifecycleEventsEnabled(true)` re-sends, for the
  current document, `commit`, `DOMContentLoaded`, `load`, `networkAlmostIdle` and
  `networkIdle` as far as each was reached, and never `init`. `FrameLoader::CommitDocumentLoader`
  sends `init` for the new loader before its `commit`. `IdlenessDetector` reports
  `networkAlmostIdle` (at most two requests in flight) no later than `networkIdle` (none).
  Puppeteer (`Frame._onLifecycleEvent`) and Playwright (`FrameManager.frameLifecycleEvent`)
  drop the lifecycle events of a loader on its `init`, so `init` must come first. Every CDP
  domain is enabled per session: a flatten-mode `sessionId` has its own agents.
* CDP `Target.setAutoAttach`, `waitForDebuggerOnStart`: "Whether to pause new targets when
  attaching to them. Use `Runtime.runIfWaitingForDebugger` to run paused targets."
  `Target.attachedToTarget.waitingForDebugger`. `Runtime.runIfWaitingForDebugger`: "Tells
  inspected instance to run if it was waiting for debugger to attach." Chromium holds a paused
  target's first navigation (`DevToolsNavigationThrottle`/`TargetHandler::Throttle`) until the
  call, which succeeds and does nothing on a target that is not waiting. Targets that existed
  before the call to `setAutoAttach` are already running and attach with
  `waitingForDebugger: false`; so does an explicit `Target.attachToTarget`.
* CDP `Emulation.setFocusEmulationEnabled`: "Enables or disables simulating a focused and active
  page." Chromium `FocusController`: `IsFocused()` is `is_focused_ || is_emulating_focus_`
  (likewise `IsActive()`); `SetFocusEmulationEnabled` calls `FocusHasChanged()` (window `focus`
  or `blur`, then the focused element's) only when `IsFocused()` changes; `Document::
  SetFocusedElement` dispatches `focus`/`blur` to elements only while the page `IsFocused()`;
  `document.hasFocus()` is true only while the page is focused and active. The system focus is
  held by one page, the front one (`Page.bringToFront`, `Target.activateTarget`).
* CDP `Browser.setDownloadBehavior(behavior, browserContextId?, downloadPath?,
  eventsEnabled?)`: `behavior` is `deny`, `allow`, `allowAndName` ("allow and name files
  according to their download guids") or `default`; `downloadPath`: "The default path to save
  downloaded files to. This is required if behavior is set to 'allow' or 'allowAndName'.";
  `eventsEnabled`: "Whether to emit download events (defaults to false)."
  `Browser.downloadWillBegin(frameId, guid, url, suggestedFilename)`,
  `Browser.downloadProgress(guid, totalBytes, receivedBytes, state)`, `state` one of
  `inProgress`, `completed`, `canceled`. Chromium `BrowserHandler::SetDownloadBehavior` resolves
  the browser context first ("Failed to find browser context") and refuses `allow` and
  `allowAndName` without a path ("downloadPath not provided"), both Invalid params.
* HTML, "process a navigate response" and "allowed to download": a response whose
  `Content-Disposition` is `attachment` (RFC 6266 4.2), or whose MIME type the user agent does
  not render, is handled as a download and the navigation commits no document; an `<a
  download>` the user agent honours (same origin, `data:` or `blob:`) downloads. Chromium
  answers such a `Page.navigate` with `errorText: "net::ERR_ABORTED"` and the frame stays on
  its document.
* CDP `Network.setCacheDisabled`: "Toggles ignoring cache for each request. If `true`, cache
  will not be used." Chromium `InspectorNetworkAgent::PrepareRequest` sets
  `FetchCacheMode::kBypassCache`, the Fetch Standard's `reload` mode (navigation requests:
  `net::LOAD_BYPASS_CACHE`). Fetch, "HTTP-network-or-cache fetch": in `reload` mode no stored
  response is selected (step 8.2 runs only for modes other than `no-store` and `reload`),
  `Pragma: no-cache` is appended when the request has no `Pragma` header and `Cache-Control:
  no-cache` when it has no `Cache-Control` header (step 8.20-8.21), and the response is still
  stored (only `no-store` skips storing).
* CDP `Performance.enable` ("Enable collecting and reporting metrics."), `Performance.disable`,
  `Performance.getMetrics` ("Retrieve current values of run-time metrics.", `metrics: Metric[]`,
  `Metric {name, value}`). Chromium `InspectorPerformanceAgent::getMetrics` answers an empty
  list while disabled; its counters (`LayoutCount`, `RecalcStyleCount`, the durations) grow by
  probes that reach only an enabled agent. Puppeteer `Page.metrics()` reads exactly
  `Timestamp`, `Documents`, `Frames`, `JSEventListeners`, `Nodes`, `LayoutCount`,
  `RecalcStyleCount`, `LayoutDuration`, `RecalcStyleDuration`, `ScriptDuration`,
  `TaskDuration`, `JSHeapUsedSize`, `JSHeapTotalSize` (`supportedMetrics`).
* CDP `Log.enable`: "Enables log domain, sends the entries collected so far to the client by
  means of the `entryAdded` notification." `Log.disable`: "Disables log domain, prevents
  further log entries from being reported to the client." `LogEntry.source` is one of `xml`,
  `javascript`, `network`, `storage`, `appcache`, `rendering`, `security`, `deprecation`,
  `worker`, `violation`, `intervention`, `recommendation`, `other`; `level` one of `verbose`,
  `info`, `warning`, `error`. Chromium `InspectorLogAgent::enable` returns at once when already
  enabled and otherwise replays the page's `ConsoleMessageStorage` (at most 1000 messages,
  oldest dropped first); console API calls go to the V8 inspector (`Runtime.consoleAPICalled`)
  and uncaught exceptions to `Runtime.exceptionThrown`, never to the storage, so Puppeteer,
  which turns both `Runtime.consoleAPICalled` and `Log.entryAdded` into console messages, sees
  each once.
* CDP `Audits.enable`: "Enables issues domain, sends the issues collected so far to the client
  by means of the `issueAdded` event." `Audits.disable`. `InspectorIssueCode`
  `MixedContentIssue` (`MixedContentResolutionStatus`: `MixedContentBlocked`,
  `MixedContentAutomaticallyUpgraded`, `MixedContentWarning`) and `CookieIssue`
  (`CookieExclusionReason` `ExcludeSameSiteNoneInsecure`). Chromium's issue storage replays like
  the log storage.
* W3C Mixed Content Level 2: a request is mixed when its client is a secure context and its URL
  is not potentially trustworthy, except a top-level navigation ("Should fetching request be
  blocked as mixed content?", item 4). An upgradeable request (destination `image`, `audio`,
  `video`) whose host is not an IP address is upgraded to `https`; every other mixed request
  is blocked.
* RFC 6265bis (draft 20) 5.7, storage model: "If the scheme component of the request-uri does
  not denote a 'secure' protocol ... and the cookie's secure-only-flag is true, then abort
  these steps and ignore the cookie entirely." and "If the cookie's same-site-flag is 'None',
  abort these steps and ignore the cookie entirely unless the cookie's secure-only-flag is
  true."
* JSON-RPC 2.0 5.1: -32602 is "Invalid params".

Deliberate readings:
* webfold has one frame per target and loads each document whole, so every stage of a load is
  reached when the load returns; the lifecycle replay re-sends all five stages. The replay is
  the answer to `setLifecycleEventsEnabled(true)` itself and, as in Chromium, does not wait
  for `Page.enable`; the events of later loads need both (`delivered`).
* Navigation events are given by code: 0 `Page.frameStartedLoading`, 1 lifecycle `init`, 2
  `Runtime.executionContextsCleared`, 3 `Page.frameNavigated`, 4
  `Runtime.executionContextCreated` (each context of the new document), 5 `commit`, 6
  `Page.domContentEventFired`, 7 `DOMContentLoaded`, 8 `Page.loadEventFired`, 9 `load`, 10
  `Page.frameStoppedLoading`, 11 `networkAlmostIdle`, 12 `networkIdle`. A new-document load
  sends them in code order, each delivered as `delivered` decides; the order is judged against
  `precedence`, the pairs the sources fix, not against the codes.
* `Browser.setDownloadBehavior` with a behavior outside the four is refused with -32602 rather
  than read as `default`. webfold has no user download directory, so `default` is `deny`
  (headless Chrome's default). Download events are sent only when `eventsEnabled` was true.
  `deny` cancels the download before any byte is written.
* A file name is bytes. Every byte below 32, 127, and `/ \ : * ? " < > |` becomes `_`; a
  name that is then empty, `.` or `..` becomes `download`. `allowAndName` uses the download's
  guid through the same rule. Choosing a free name when the file exists (`name (1).ext`) is a
  loop in Rust and is not a kernel; it must never overwrite a file.
* A completed body is one whose received length equals the announced length (or whose length
  was not announced, `totalBytes = 0`); a body that ends short is reported `canceled`, the
  only other terminal state CDP has.
* Metric values are judged as naturals: counts as they are, times in microseconds.
* Log entry sources are coded 0-12 in the CDP order above, 13 for a console API call and 14
  for an uncaught exception (the two that are Runtime events).
* Entries of `Log` and issues of `Audits` are streams with a page-wide store of at most
  `1000` (oldest dropped first) that `enable` replays; within one enabled period an entry is
  sent exactly once.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
must call; `MoliProofs.lean` will prove each equal to its function here (codes as `u8`, counts
as `u32`/`u64`, read with `toNat`):
* `cdp_nav_event_delivered(event: u8, page: bool, lifecycle: bool, runtime: bool) -> bool` is
  `deliveredCode`.
* `cdp_lifecycle_replayed(event: u8) -> bool` is `replayedCode`.
* `cdp_target_start_paused(auto_attach: bool, wait_for_debugger: bool, new_target: bool) ->
  bool` is `startPaused`.
* `cdp_debugger_release(paused: bool) -> bool` is `releases`.
* `cdp_focus_effective(system_focused: bool, emulated: bool) -> bool` is `effective`.
* `cdp_focus_change(was_system: bool, was_emulated: bool, now_system: bool, now_emulated: bool)
  -> u8` is `focusChange` (0 none, 1 focus, 2 blur).
* `cdp_download_params(behavior: u8, has_path: bool, context_known: bool) -> u8` is
  `paramsCode` (0 accept, 1 unknown context, 2 unknown behavior, 3 path required; behavior
  codes 0 deny, 1 allow, 2 allowAndName, 3 default).
* `cdp_download_route(behavior: u8) -> u8` is `routeCode` (0 cancel, 1 suggested name, 2 guid).
* `cdp_is_download(attachment: bool, renderable: bool, download_attr: bool, attr_honoured: bool)
  -> bool` is `isDownload`.
* `cdp_download_name_byte(b: u8) -> u8` is `nameByte`.
* `cdp_download_name_fallback(len: u64, first: u8, second: u8) -> bool` is `fallback` (`first`
  and `second` are 0 past the end of the name).
* `cdp_download_progress(received: u64, total: u64, finished: bool, canceled: bool) -> u8` is
  `progressCode` (0 inProgress, 1 completed, 2 canceled).
* `cdp_cache_read_allowed(disabled: bool, proxied: bool, credentialed: bool) -> bool` is
  `readAllowed`.
* `cdp_cache_write_allowed(disabled: bool, proxied: bool, credentialed: bool, cacheable: bool)
  -> bool` is `writeAllowed`.
* `cdp_cache_request_headers(disabled: bool, has_pragma: bool, has_cache_control: bool) -> u8`
  is `noCacheHeaders` (bit 0 append `Pragma: no-cache`, bit 1 append `Cache-Control:
  no-cache`).
* `cdp_perf_counter_step(enabled: bool, acc: u64, inc: u64) -> u64` is `counterStep`.
* `cdp_stream_enable_replays(was_enabled: bool) -> bool` is `enableReplays`.
* `cdp_stream_evicts(len: u32, cap: u32) -> bool` is `evicts`.
* `cdp_log_entry(source: u8) -> bool` is `logEntryCode`.
* `cdp_mixed_content(client_secure: bool, url_trustworthy: bool, top_level: bool,
  upgradeable: bool, host_is_ip: bool) -> u8` is `mixedStatus` (0 not mixed, 1 upgraded, 2
  blocked).
* `cdp_cookie_verdict(secure: bool, same_site_none: bool, origin_secure: bool) -> u8` is
  `cookieVerdict` (0 store, 1 exclude `ExcludeSameSiteNoneInsecure`, 2 exclude secure-only from
  an insecure origin).
-/

namespace HeldCdp

/-! ### Bool and list facts (no `propext`) -/

theorem and_true_iff : ∀ (a b : Bool), (a && b) = true ↔ a = true ∧ b = true
  | true, _ => ⟨fun h => ⟨rfl, h⟩, fun h => h.2⟩
  | false, _ => ⟨fun h => Bool.noConfusion h, fun h => Bool.noConfusion h.1⟩

theorem or_true_iff : ∀ (a b : Bool), (a || b) = true ↔ a = true ∨ b = true
  | true, _ => ⟨fun _ => Or.inl rfl, fun _ => rfl⟩
  | false, _ => ⟨Or.inr, fun h => h.elim (fun h => Bool.noConfusion h) id⟩

theorem append_nil' {α : Type} : ∀ (l : List α), l ++ [] = l
  | [] => rfl
  | a :: l => congrArg (a :: ·) (append_nil' l)

theorem append_assoc' {α : Type} : ∀ (a b c : List α), a ++ b ++ c = a ++ (b ++ c)
  | [], _, _ => rfl
  | x :: a, b, c => congrArg (x :: ·) (append_assoc' a b c)

theorem length_snoc {α : Type} : ∀ (l : List α) (e : α), (l ++ [e]).length = l.length + 1
  | [], _ => rfl
  | _ :: l, e => congrArg (· + 1) (length_snoc l e)

/-! ### Ranked lists: strictly increasing keys -/

/-- Each element's key is below the next one's. -/
def ranked {α : Type} (k : α → Nat) : List α → Bool
  | [] => true
  | [_] => true
  | a :: b :: l => decide (k a < k b) && ranked k (b :: l)

theorem ranked_tail {α : Type} (k : α → Nat) :
    ∀ (a : α) (l : List α), ranked k (a :: l) = true → ranked k l = true
  | _, [], _ => rfl
  | _, _ :: _, h => ((and_true_iff _ _).mp h).2

/-- In a ranked list the head's key is below every later key. -/
theorem ranked_head_lt {α : Type} (k : α → Nat) :
    ∀ (a : α) (l : List α), ranked k (a :: l) = true → ∀ y, y ∈ l → k a < k y
  | _, [], _, _, hy => nomatch hy
  | a, b :: l, h, y, hy => by
      have h' := (and_true_iff _ _).mp h
      have hab : k a < k b := of_decide_eq_true h'.1
      cases hy with
      | head _ => exact hab
      | tail _ hm => exact Nat.lt_trans hab (ranked_head_lt k b l h'.2 y hm)

/-- A list whose head is below every later key, and whose tail is ranked, is ranked. -/
theorem ranked_cons {α : Type} (k : α → Nat) :
    ∀ (a : α) (l : List α), (∀ y, y ∈ l → k a < k y) → ranked k l = true →
      ranked k (a :: l) = true
  | _, [], _, _ => rfl
  | _, b :: l, hlt, hr =>
      (and_true_iff _ _).mpr ⟨decide_eq_true (hlt b (List.Mem.head l)), hr⟩

theorem ranked_suffix {α : Type} (k : α → Nat) :
    ∀ (l1 l2 : List α), ranked k (l1 ++ l2) = true → ranked k l2 = true
  | [], _, h => h
  | a :: l1, l2, h => ranked_suffix k l1 l2 (ranked_tail k a (l1 ++ l2) h)

/-- In a ranked list nothing after an element has a key at or below its key. -/
theorem ranked_no_inversion {α : Type} (k : α → Nat) (l1 l2 : List α) (b a : α)
    (h : ranked k (l1 ++ b :: l2) = true) (ha : a ∈ l2) : k b < k a :=
  ranked_head_lt k b l2 (ranked_suffix k l1 (b :: l2) h) a ha

/-- The elements a test keeps, in order. -/
def keep {α : Type} (p : α → Bool) : List α → List α
  | [] => []
  | a :: l => if p a = true then a :: keep p l else keep p l

theorem mem_of_mem_keep {α : Type} (p : α → Bool) :
    ∀ (l : List α) (x : α), x ∈ keep p l → x ∈ l
  | [], _, h => nomatch h
  | a :: l, x, h => by
      by_cases hp : p a = true
      · have h' : x ∈ a :: keep p l := by
          have e : keep p (a :: l) = a :: keep p l := if_pos hp
          exact e ▸ h
        cases h' with
        | head _ => exact List.Mem.head l
        | tail _ hm => exact List.Mem.tail a (mem_of_mem_keep p l x hm)
      · have e : keep p (a :: l) = keep p l := if_neg hp
        exact List.Mem.tail a (mem_of_mem_keep p l x (e ▸ h))

theorem kept_passes {α : Type} (p : α → Bool) :
    ∀ (l : List α) (x : α), x ∈ keep p l → p x = true
  | [], _, h => nomatch h
  | a :: l, x, h => by
      by_cases hp : p a = true
      · have h' : x ∈ a :: keep p l := by
          have e : keep p (a :: l) = a :: keep p l := if_pos hp
          exact e ▸ h
        cases h' with
        | head _ => exact hp
        | tail _ hm => exact kept_passes p l x hm
      · have e : keep p (a :: l) = keep p l := if_neg hp
        exact kept_passes p l x (e ▸ h)

/-- Keeping some elements of a ranked list leaves it ranked. -/
theorem ranked_keep {α : Type} (k : α → Nat) (p : α → Bool) :
    ∀ (l : List α), ranked k l = true → ranked k (keep p l) = true
  | [], _ => rfl
  | a :: l, h => by
      have ht := ranked_keep k p l (ranked_tail k a l h)
      by_cases hp : p a = true
      · have e : keep p (a :: l) = a :: keep p l := if_pos hp
        rw [e]
        exact ranked_cons k a (keep p l)
          (fun y hy => ranked_head_lt k a l h y (mem_of_mem_keep p l y hy)) ht
      · have e : keep p (a :: l) = keep p l := if_neg hp
        rw [e]
        exact ht

/-- No element occurs twice in a ranked list. -/
theorem ranked_unique {α : Type} (k : α → Nat) (l1 l2 : List α) (a : α)
    (h : ranked k (l1 ++ a :: l2) = true) (ha : a ∈ l2) : False :=
  Nat.lt_irrefl _ (ranked_no_inversion k l1 l2 a a h ha)

/-! ### Sessions -/

/-- What one CDP session (one flatten-mode `sessionId`) has switched on. -/
structure Flags where
  page : Bool
  lifecycle : Bool
  runtime : Bool
  log : Bool
  audits : Bool
  performance : Bool
  cacheDisabled : Bool

/-- `upd f n v` is `f` with `n` mapped to `v`. -/
def upd {α : Type} (f : Nat → α) (n : Nat) (v : α) : Nat → α :=
  fun m => if m = n then v else f m

/-- A command on session `s` changes that session's flags only. -/
def onSession (ss : Nat → Flags) (s : Nat) (g : Flags → Flags) : Nat → Flags :=
  upd ss s (g (ss s))

def pageEnable (f : Flags) : Flags := { f with page := true }
def pageDisable (f : Flags) : Flags := { f with page := false }
def setLifecycle (on : Bool) (f : Flags) : Flags := { f with lifecycle := on }
def setCacheDisabled (on : Bool) (f : Flags) : Flags := { f with cacheDisabled := on }

/-- One session's command never changes another session's flags. -/
theorem other_sessions_unchanged (ss : Nat → Flags) (s t : Nat) (g : Flags → Flags)
    (h : t ≠ s) : onSession ss s g t = ss t :=
  if_neg h

theorem onSession_self (ss : Nat → Flags) (s : Nat) (g : Flags → Flags) :
    onSession ss s g s = g (ss s) :=
  if_pos rfl

/-! ### Navigation events -/

inductive NavEvent where
  | frameStartedLoading
  | init
  | contextsCleared
  | frameNavigated
  | contextCreated
  | commit
  | domContentEventFired
  | domContentLoaded
  | loadEventFired
  | load
  | frameStoppedLoading
  | networkAlmostIdle
  | networkIdle

def NavEvent.code : NavEvent → Nat
  | .frameStartedLoading => 0
  | .init => 1
  | .contextsCleared => 2
  | .frameNavigated => 3
  | .contextCreated => 4
  | .commit => 5
  | .domContentEventFired => 6
  | .domContentLoaded => 7
  | .loadEventFired => 8
  | .load => 9
  | .frameStoppedLoading => 10
  | .networkAlmostIdle => 11
  | .networkIdle => 12

def NavEvent.ofCode : Nat → Option NavEvent
  | 0 => some .frameStartedLoading
  | 1 => some .init
  | 2 => some .contextsCleared
  | 3 => some .frameNavigated
  | 4 => some .contextCreated
  | 5 => some .commit
  | 6 => some .domContentEventFired
  | 7 => some .domContentLoaded
  | 8 => some .loadEventFired
  | 9 => some .load
  | 10 => some .frameStoppedLoading
  | 11 => some .networkAlmostIdle
  | 12 => some .networkIdle
  | _ => none

theorem NavEvent.ofCode_code : ∀ e : NavEvent, NavEvent.ofCode e.code = some e
  | .frameStartedLoading => rfl
  | .init => rfl
  | .contextsCleared => rfl
  | .frameNavigated => rfl
  | .contextCreated => rfl
  | .commit => rfl
  | .domContentEventFired => rfl
  | .domContentLoaded => rfl
  | .loadEventFired => rfl
  | .load => rfl
  | .frameStoppedLoading => rfl
  | .networkAlmostIdle => rfl
  | .networkIdle => rfl

/-- The domain whose enable gates an event. -/
inductive Domain where
  | page
  | lifecycle
  | runtime

def NavEvent.domain : NavEvent → Domain
  | .frameStartedLoading => .page
  | .init => .lifecycle
  | .contextsCleared => .runtime
  | .frameNavigated => .page
  | .contextCreated => .runtime
  | .commit => .lifecycle
  | .domContentEventFired => .page
  | .domContentLoaded => .lifecycle
  | .loadEventFired => .page
  | .load => .lifecycle
  | .frameStoppedLoading => .page
  | .networkAlmostIdle => .lifecycle
  | .networkIdle => .lifecycle

/-- Whether a session with these enables receives an event of this domain: Page events need
    `Page.enable`, lifecycle events need it and `setLifecycleEventsEnabled(true)`, Runtime
    events need `Runtime.enable`. -/
def domainDelivered (page lifecycle runtime : Bool) : Domain → Bool
  | .page => page
  | .lifecycle => page && lifecycle
  | .runtime => runtime

def delivered (page lifecycle runtime : Bool) (e : NavEvent) : Bool :=
  domainDelivered page lifecycle runtime e.domain

/-- `cdp_nav_event_delivered`: an unknown code is never delivered. -/
def deliveredCode (event : Nat) (page lifecycle runtime : Bool) : Bool :=
  match NavEvent.ofCode event with
  | some e => delivered page lifecycle runtime e
  | none => false

theorem deliveredCode_spec (e : NavEvent) (page lifecycle runtime : Bool) :
    deliveredCode e.code page lifecycle runtime = delivered page lifecycle runtime e := by
  unfold deliveredCode
  rw [NavEvent.ofCode_code]

/-- The events of a new-document load, in the order they are sent. -/
def navSequence : List NavEvent :=
  [.frameStartedLoading, .init, .contextsCleared, .frameNavigated, .contextCreated, .commit,
    .domContentEventFired, .domContentLoaded, .loadEventFired, .load, .frameStoppedLoading,
    .networkAlmostIdle, .networkIdle]

/-- The order the sources fix: `(a, b)` means `a` is sent before `b`. Loading starts first;
    `init` precedes every other lifecycle event of its loader; the stale contexts are cleared
    before the new ones are announced; the document commits before it loads; its main world
    exists before `DOMContentLoaded`; `domContentEventFired` precedes the `DOMContentLoaded`
    lifecycle event and `loadEventFired` precedes `load`; `DOMContentLoaded` precedes `load`;
    loading stops after `load`; idleness is judged after `commit`, and almost idle comes no
    later than idle. -/
def precedence : List (NavEvent × NavEvent) :=
  [(.frameStartedLoading, .init), (.frameStartedLoading, .contextsCleared),
    (.frameStartedLoading, .frameNavigated), (.frameStartedLoading, .contextCreated),
    (.frameStartedLoading, .commit), (.frameStartedLoading, .domContentEventFired),
    (.frameStartedLoading, .domContentLoaded), (.frameStartedLoading, .loadEventFired),
    (.frameStartedLoading, .load), (.frameStartedLoading, .frameStoppedLoading),
    (.frameStartedLoading, .networkAlmostIdle), (.frameStartedLoading, .networkIdle),
    (.init, .commit), (.init, .domContentLoaded), (.init, .load),
    (.init, .networkAlmostIdle), (.init, .networkIdle),
    (.contextsCleared, .contextCreated),
    (.frameNavigated, .domContentEventFired), (.frameNavigated, .domContentLoaded),
    (.frameNavigated, .loadEventFired), (.frameNavigated, .load),
    (.contextCreated, .domContentEventFired),
    (.commit, .domContentLoaded), (.commit, .networkAlmostIdle),
    (.domContentEventFired, .domContentLoaded), (.domContentEventFired, .loadEventFired),
    (.domContentLoaded, .load), (.loadEventFired, .load),
    (.loadEventFired, .frameStoppedLoading),
    (.networkAlmostIdle, .networkIdle)]

def pairListed (x y : Nat) : List (NavEvent × NavEvent) → Bool
  | [] => false
  | p :: l => (decide (p.1.code = x) && decide (p.2.code = y)) || pairListed x y l

/-- `a` must be sent before `b`. -/
def mustPrecede (a b : NavEvent) : Bool := pairListed a.code b.code precedence

def allLt : List (NavEvent × NavEvent) → Bool
  | [] => true
  | p :: l => decide (p.1.code < p.2.code) && allLt l

theorem pairListed_lt (x y : Nat) :
    ∀ l, allLt l = true → pairListed x y l = true → x < y
  | [], _, h => Bool.noConfusion h
  | p :: l, ha, h => by
      have ha' := (and_true_iff _ _).mp ha
      cases (or_true_iff _ _).mp h with
      | inl hp =>
          have hp' := (and_true_iff _ _).mp hp
          have e1 : p.1.code = x := of_decide_eq_true hp'.1
          have e2 : p.2.code = y := of_decide_eq_true hp'.2
          have hlt : p.1.code < p.2.code := of_decide_eq_true ha'.1
          rw [e1, e2] at hlt
          exact hlt
      | inr hr => exact pairListed_lt x y l ha'.2 hr

theorem precedence_allLt : allLt precedence = true := rfl

/-- Every required pair is in code order. -/
theorem mustPrecede_lt (a b : NavEvent) (h : mustPrecede a b = true) : a.code < b.code :=
  pairListed_lt a.code b.code precedence precedence_allLt h

theorem navSequence_ranked : ranked NavEvent.code navSequence = true := rfl

/-- What one session receives of a load. -/
def stream (page lifecycle runtime : Bool) : List NavEvent :=
  keep (delivered page lifecycle runtime) navSequence

theorem stream_ranked (page lifecycle runtime : Bool) :
    ranked NavEvent.code (stream page lifecycle runtime) = true :=
  ranked_keep NavEvent.code _ navSequence navSequence_ranked

/-- No event a session receives comes after an event it must precede. -/
theorem stream_respects_precedence (page lifecycle runtime : Bool) (l1 l2 : List NavEvent)
    (a b : NavEvent) (h : stream page lifecycle runtime = l1 ++ b :: l2) (ha : a ∈ l2) :
    mustPrecede a b = false := by
  cases hm : mustPrecede a b with
  | false => rfl
  | true =>
      have hr := stream_ranked page lifecycle runtime
      rw [h] at hr
      exact absurd (mustPrecede_lt a b hm)
        (Nat.lt_asymm (ranked_no_inversion NavEvent.code l1 l2 b a hr ha))

/-- No event is received twice in one load. -/
theorem stream_no_duplicate (page lifecycle runtime : Bool) (l1 l2 : List NavEvent)
    (a : NavEvent) (h : stream page lifecycle runtime = l1 ++ a :: l2) (ha : a ∈ l2) : False := by
  have hr := stream_ranked page lifecycle runtime
  rw [h] at hr
  exact ranked_unique NavEvent.code l1 l2 a hr ha

/-- Every received event is one its session enabled. -/
theorem stream_delivered (page lifecycle runtime : Bool) (e : NavEvent)
    (h : e ∈ stream page lifecycle runtime) : delivered page lifecycle runtime e = true :=
  kept_passes _ navSequence e h

/-- Without `Page.enable` no Page or lifecycle event is received. -/
theorem no_page_event_without_enable (lifecycle runtime : Bool) (e : NavEvent)
    (h : e ∈ stream false lifecycle runtime) : e.domain = .runtime := by
  have hd := stream_delivered false lifecycle runtime e h
  unfold delivered at hd
  revert hd
  cases e.domain with
  | page => exact fun hd => Bool.noConfusion hd
  | lifecycle => exact fun hd => Bool.noConfusion hd
  | runtime => exact fun _ => rfl

/-- A lifecycle event is received only with both `Page.enable` and
    `setLifecycleEventsEnabled(true)`. -/
theorem lifecycle_needs_both (page lifecycle runtime : Bool) (e : NavEvent)
    (hl : e.domain = .lifecycle) (h : e ∈ stream page lifecycle runtime) :
    page = true ∧ lifecycle = true := by
  have hd := stream_delivered page lifecycle runtime e h
  unfold delivered at hd
  rw [hl] at hd
  exact (and_true_iff _ _).mp hd

/-- A Runtime event is received only with `Runtime.enable`. -/
theorem runtime_needs_enable (page lifecycle runtime : Bool) (e : NavEvent)
    (hr : e.domain = .runtime) (h : e ∈ stream page lifecycle runtime) : runtime = true := by
  have hd := stream_delivered page lifecycle runtime e h
  unfold delivered at hd
  rw [hr] at hd
  exact hd

/-- With everything enabled the whole load is received, in order. -/
theorem stream_all_enabled : stream true true true = navSequence := rfl

/-- `Page.enable` alone: the Page events and nothing else. -/
theorem stream_page_only :
    stream true false false =
      [.frameStartedLoading, .frameNavigated, .domContentEventFired, .loadEventFired,
        .frameStoppedLoading] := rfl

/-- Nothing at all without any enable. -/
theorem stream_none : stream false true false = [] := rfl

def isLifecycle (e : NavEvent) : Bool :=
  match e.domain with
  | .page => false
  | .lifecycle => true
  | .runtime => false

/-- The lifecycle names a fully enabled session receives, `init` first. -/
theorem lifecycle_names (runtime : Bool) :
    keep isLifecycle (stream true true runtime) =
      [.init, .commit, .domContentLoaded, .load, .networkAlmostIdle, .networkIdle] := by
  cases runtime <;> rfl

/-- `setLifecycleEventsEnabled(true)` re-sends the stages the current document reached, never
    `init`. -/
def replayed : NavEvent → Bool
  | .frameStartedLoading => false
  | .init => false
  | .contextsCleared => false
  | .frameNavigated => false
  | .contextCreated => false
  | .commit => true
  | .domContentEventFired => false
  | .domContentLoaded => true
  | .loadEventFired => false
  | .load => true
  | .frameStoppedLoading => false
  | .networkAlmostIdle => true
  | .networkIdle => true

/-- `cdp_lifecycle_replayed`. -/
def replayedCode (event : Nat) : Bool :=
  match NavEvent.ofCode event with
  | some e => replayed e
  | none => false

theorem replayedCode_spec (e : NavEvent) : replayedCode e.code = replayed e := by
  unfold replayedCode
  rw [NavEvent.ofCode_code]

def replaySequence : List NavEvent := keep replayed navSequence

theorem replaySequence_eq :
    replaySequence = [.commit, .domContentLoaded, .load, .networkAlmostIdle, .networkIdle] := rfl

theorem replay_is_lifecycle (e : NavEvent) (h : replayed e = true) : e.domain = .lifecycle := by
  cases e <;> first | rfl | exact Bool.noConfusion h

theorem replay_ranked : ranked NavEvent.code replaySequence = true := rfl

/-! ### Downloads in navigation -/

/-- A navigation response is a download: `Content-Disposition: attachment`, a MIME type that
    is not rendered, or an honoured `<a download>`. -/
def isDownload (attachment renderable downloadAttr attrHonoured : Bool) : Bool :=
  attachment || !renderable || (downloadAttr && attrHonoured)

/-- What a navigation sends: a download commits nothing; it starts and stops loading. -/
def navEvents (download : Bool) : List NavEvent :=
  match download with
  | true => [.frameStartedLoading, .frameStoppedLoading]
  | false => navSequence

/-- The events that mean a new document. -/
def commits : NavEvent → Bool
  | .frameStartedLoading => false
  | .init => true
  | .contextsCleared => true
  | .frameNavigated => true
  | .contextCreated => true
  | .commit => true
  | .domContentEventFired => true
  | .domContentLoaded => true
  | .loadEventFired => true
  | .load => true
  | .frameStoppedLoading => false
  | .networkAlmostIdle => true
  | .networkIdle => true

/-- A download never commits a document. -/
theorem download_commits_nothing : keep commits (navEvents true) = [] := rfl

/-- An attachment is always a download, whatever its MIME type. -/
theorem attachment_downloads (renderable downloadAttr attrHonoured : Bool) :
    isDownload true renderable downloadAttr attrHonoured = true := rfl

/-- A rendered inline response without an honoured `download` attribute is a document. -/
theorem inline_navigates (downloadAttr : Bool) :
    isDownload false true downloadAttr false = false := by
  cases downloadAttr <;> rfl

/-- `Page.navigate` of a download answers `errorText: "net::ERR_ABORTED"`. -/
def navigateAborted (download : Bool) : Bool := download

/-! ### Paused targets -/

/-- A target starts paused when the session auto-attaches with `waitForDebuggerOnStart` and the
    target is created after that call. -/
def startPaused (autoAttach waitForDebugger newTarget : Bool) : Bool :=
  autoAttach && waitForDebugger && newTarget

/-- A target's run state: whether it waits for the debugger, and whether its first load (the
    `url` of `Target.createTarget`) has been released. -/
structure Run where
  paused : Bool
  started : Bool

def create (autoAttach waitForDebugger newTarget : Bool) : Run :=
  match startPaused autoAttach waitForDebugger newTarget with
  | true => ⟨true, false⟩
  | false => ⟨false, true⟩

/-- `cdp_debugger_release`: whether `Runtime.runIfWaitingForDebugger` releases the held
    start. -/
def releases (paused : Bool) : Bool := paused

/-- `Runtime.runIfWaitingForDebugger`. -/
def run (r : Run) : Run :=
  match releases r.paused with
  | true => ⟨false, true⟩
  | false => r

/-- `waitingForDebugger` in `Target.attachedToTarget`. -/
def waitingForDebugger (r : Run) : Bool := r.paused

/-- A created target is paused exactly when it has not started. -/
theorem create_paused_iff_not_started (a w n : Bool) :
    (create a w n).paused = !(create a w n).started := by
  unfold create
  cases startPaused a w n <;> rfl

/-- A paused target has not started: nothing of its `url` is fetched or committed. -/
theorem paused_not_started (a w n : Bool) (h : (create a w n).paused = true) :
    (create a w n).started = false := by
  have e := create_paused_iff_not_started a w n
  rw [h] at e
  cases hs : (create a w n).started with
  | false => rfl
  | true => rw [hs] at e; exact Bool.noConfusion e

/-- A target that existed before `setAutoAttach`, or that was attached explicitly, is never
    paused. -/
theorem existing_never_paused (a w : Bool) : (create a w false).paused = false := by
  cases a <;> cases w <;> rfl

/-- Without `waitForDebuggerOnStart` nothing is paused. -/
theorem no_wait_never_paused (a n : Bool) : (create a false n).paused = false := by
  cases a <;> cases n <;> rfl

/-- `waitForDebuggerOnStart` on a new auto-attached target pauses it (the method is not a
    no-op). -/
theorem wait_pauses : (create true true true).paused = true := rfl

/-- Running a paused target releases it: it is running and started. -/
theorem run_releases (r : Run) (h : r.paused = true) : run r = ⟨false, true⟩ := by
  unfold run releases
  rw [h]

/-- Running a target that is not waiting changes nothing. -/
theorem run_not_paused (r : Run) (h : r.paused = false) : run r = r := by
  unfold run releases
  rw [h]

/-- The start is released at most once: a second run is a no-op. -/
theorem run_idempotent (r : Run) : run (run r) = run r := by
  cases r with
  | mk p s => cases p <;> rfl

/-- A run never pauses a target and never un-starts one. -/
theorem run_monotone (r : Run) (h : r.started = true) : (run r).started = true := by
  cases r with
  | mk p s => cases p <;> first | rfl | exact h

theorem run_unpauses (r : Run) : (run r).paused = false := by
  cases r with
  | mk p s => cases p with
    | true => rfl
    | false => rfl

/-! ### Focus -/

/-- `FocusController::IsFocused()` (and `IsActive()`): system focus or emulation. -/
def effective (systemFocused emulated : Bool) : Bool := systemFocused || emulated

/-- `document.hasFocus()` of the (only) frame. -/
def hasFocus (systemFocused emulated : Bool) : Bool := effective systemFocused emulated

/-- Element `focus`/`blur` events are dispatched only while the page is focused. -/
def elementEventsDispatched (systemFocused emulated : Bool) : Bool :=
  effective systemFocused emulated

/-- The system focus is the front page's. -/
def systemFocus (front page : Nat) : Bool := decide (page = front)

/-- `cdp_focus_change`: 0 nothing, 1 window and element `focus`, 2 window and element `blur`. -/
def focusChange (wasSystem wasEmulated nowSystem nowEmulated : Bool) : Nat :=
  match effective wasSystem wasEmulated, effective nowSystem nowEmulated with
  | false, false => 0
  | false, true => 1
  | true, false => 2
  | true, true => 0

/-- With emulation a page has focus whatever the system focus. -/
theorem emulation_focuses (systemFocused : Bool) : hasFocus systemFocused true = true := by
  cases systemFocused <;> rfl

/-- With emulation element focus events are dispatched. -/
theorem emulation_dispatches (systemFocused : Bool) :
    elementEventsDispatched systemFocused true = true := by
  cases systemFocused <;> rfl

/-- Without emulation focus is the system focus. -/
theorem no_emulation_is_system (systemFocused : Bool) :
    hasFocus systemFocused false = systemFocused := by
  cases systemFocused <;> rfl

/-- Without emulation two pages never both have focus. -/
theorem one_focused_page (front p q : Nat)
    (hp : hasFocus (systemFocus front p) false = true)
    (hq : hasFocus (systemFocus front q) false = true) : p = q := by
  rw [no_emulation_is_system] at hp hq
  exact (of_decide_eq_true hp).trans (of_decide_eq_true hq).symm

/-- A background page without emulation has no focus and dispatches no element focus events. -/
theorem background_unfocused (front p : Nat) (h : p ≠ front) :
    hasFocus (systemFocus front p) false = false ∧
      elementEventsDispatched (systemFocus front p) false = false := by
  have e : systemFocus front p = false := decide_eq_false h
  rw [e]
  exact ⟨rfl, rfl⟩

/-- An event fires only when the effective focus changes. -/
theorem focusChange_none_iff (ws we ns ne : Bool) :
    focusChange ws we ns ne = 0 ↔ effective ws we = effective ns ne := by
  unfold focusChange
  cases effective ws we <;> cases effective ns ne <;>
    exact ⟨fun h => by first | rfl | exact Nat.noConfusion h,
      fun h => by first | rfl | exact Bool.noConfusion h⟩

/-- Turning emulation on for a background page fires `focus`. -/
theorem emulation_on_background_fires_focus :
    focusChange false false false true = 1 := rfl

/-- Toggling emulation on the front page fires nothing. -/
theorem emulation_on_front_silent (we ne : Bool) : focusChange true we true ne = 0 := by
  cases we <;> cases ne <;> rfl

/-- Losing the system focus under emulation fires nothing. -/
theorem emulated_page_keeps_focus (ws ns : Bool) : focusChange ws true ns true = 0 := by
  cases ws <;> cases ns <;> rfl

/-! ### `Browser.setDownloadBehavior` -/

inductive Behavior where
  | deny
  | allow
  | allowAndName
  | default

def Behavior.code : Behavior → Nat
  | .deny => 0
  | .allow => 1
  | .allowAndName => 2
  | .default => 3

def Behavior.ofCode : Nat → Option Behavior
  | 0 => some .deny
  | 1 => some .allow
  | 2 => some .allowAndName
  | 3 => some .default
  | _ => none

theorem Behavior.ofCode_code : ∀ b : Behavior, Behavior.ofCode b.code = some b
  | .deny => rfl
  | .allow => rfl
  | .allowAndName => rfl
  | .default => rfl

/-- Whether a behavior writes files, and so needs `downloadPath`. -/
def Behavior.writes : Behavior → Bool
  | .deny => false
  | .allow => true
  | .allowAndName => true
  | .default => false

/-- `cdp_download_params`: 0 accept, 1 unknown browser context, 2 unknown behavior, 3
    `downloadPath` required. All refusals are -32602. -/
def paramsCode (behavior : Nat) (hasPath contextKnown : Bool) : Nat :=
  match contextKnown with
  | false => 1
  | true =>
      match Behavior.ofCode behavior with
      | none => 2
      | some b =>
          match b.writes, hasPath with
          | true, false => 3
          | true, true => 0
          | false, _ => 0

/-- Where a download goes. -/
inductive Route where
  | cancel
  | suggested
  | guid

def Route.code : Route → Nat
  | .cancel => 0
  | .suggested => 1
  | .guid => 2

/-- `deny` and `default` (webfold's default is deny) cancel; `allow` saves under the suggested
    name, `allowAndName` under the guid. -/
def route : Behavior → Route
  | .deny => .cancel
  | .allow => .suggested
  | .allowAndName => .guid
  | .default => .cancel

/-- `cdp_download_route`: an unknown code (never accepted) cancels. -/
def routeCode (behavior : Nat) : Nat :=
  match Behavior.ofCode behavior with
  | some b => (route b).code
  | none => 0

theorem routeCode_spec (b : Behavior) : routeCode b.code = (route b).code := by
  unfold routeCode
  rw [Behavior.ofCode_code]

/-- An unknown browser context is refused first. -/
theorem unknown_context_refused (behavior : Nat) (hasPath : Bool) :
    paramsCode behavior hasPath false = 1 := rfl

/-- A behavior outside the four is refused, not read as `default`. -/
theorem unknown_behavior_refused (behavior : Nat) (hasPath : Bool) (h : 4 ≤ behavior) :
    paramsCode behavior hasPath true = 2 := by
  unfold paramsCode
  have e : Behavior.ofCode behavior = none := by
    match behavior, h with
    | n + 4, _ => rfl
  rw [e]

/-- `allow` and `allowAndName` without `downloadPath` are refused. -/
theorem writing_needs_path (b : Behavior) (hw : b.writes = true) :
    paramsCode b.code false true = 3 := by
  cases b <;> first | rfl | exact Bool.noConfusion hw

/-- An accepted behavior that writes has a path. -/
theorem accepted_write_has_path (b : Behavior) (hasPath : Bool)
    (ha : paramsCode b.code hasPath true = 0) (hw : (route b).code ≠ 0) : hasPath = true := by
  cases b <;> cases hasPath <;> first | rfl | exact Nat.noConfusion ha | exact absurd rfl hw

/-- `deny` and `default` never write a file. -/
theorem deny_never_writes : routeCode Behavior.deny.code = 0 := rfl

theorem default_never_writes : routeCode Behavior.default.code = 0 := rfl

/-- The method has an effect: `allow` saves, `allowAndName` names by guid. -/
theorem allow_saves : routeCode Behavior.allow.code = 1 := rfl

theorem allowAndName_guid : routeCode Behavior.allowAndName.code = 2 := rfl

/-- Download events are sent only when `eventsEnabled` was true. -/
def downloadEvents {α : Type} (eventsEnabled : Bool) (evs : List α) : List α :=
  match eventsEnabled with
  | true => evs
  | false => []

theorem no_events_unless_enabled {α : Type} (evs : List α) : downloadEvents false evs = [] := rfl

/-! ### Download file names -/

/-- A byte that may not stand in a file name. -/
def unsafeByte (b : Nat) : Bool :=
  decide (b < 32) || decide (b = 127) || decide (b = 47) || decide (b = 92) ||
    decide (b = 58) || decide (b = 42) || decide (b = 63) || decide (b = 34) ||
    decide (b = 60) || decide (b = 62) || decide (b = 124)

/-- `cdp_download_name_byte`: an unsafe byte becomes `_` (95). -/
def nameByte (b : Nat) : Nat :=
  match unsafeByte b with
  | true => 95
  | false => b

def sanitize : List Nat → List Nat
  | [] => []
  | b :: l => nameByte b :: sanitize l

/-- The name a sanitized name falls back to when it is empty, `.` or `..`. -/
def fallbackList : List Nat → Bool
  | [] => true
  | [a] => decide (a = 46)
  | [a, b] => decide (a = 46) && decide (b = 46)
  | _ :: _ :: _ :: _ => false

/-- The byte at `i`, 0 past the end. -/
def byteAt : List Nat → Nat → Nat
  | [], _ => 0
  | a :: _, 0 => a
  | _ :: l, i + 1 => byteAt l i

/-- `cdp_download_name_fallback`, on the length and the first two bytes. -/
def fallback (len first second : Nat) : Bool :=
  decide (len = 0) || (decide (len = 1) && decide (first = 46)) ||
    (decide (len = 2) && decide (first = 46) && decide (second = 46))

theorem fallback_spec : ∀ l : List Nat, fallback l.length (byteAt l 0) (byteAt l 1) = fallbackList l
  | [] => rfl
  | [a] => by
      show (false || (true && decide (a = 46)) || (false && decide (a = 46) && decide (0 = 46))) =
        decide (a = 46)
      cases decide (a = 46) <;> rfl
  | [a, b] => by
      show (false || (false && decide (a = 46)) ||
          (true && decide (a = 46) && decide (b = 46))) = (decide (a = 46) && decide (b = 46))
      cases decide (a = 46) <;> cases decide (b = 46) <;> rfl
  | a :: b :: c :: l => by
      show (decide (l.length + 3 = 0) || (decide (l.length + 3 = 1) && decide (a = 46)) ||
          (decide (l.length + 3 = 2) && decide (a = 46) && decide (b = 46))) = false
      have h0 : decide (l.length + 3 = 0) = false := decide_eq_false (fun h => Nat.noConfusion h)
      have h1 : decide (l.length + 3 = 1) = false :=
        decide_eq_false (fun h => Nat.noConfusion (Nat.succ.inj h))
      have h2 : decide (l.length + 3 = 2) = false :=
        decide_eq_false (fun h => Nat.noConfusion (Nat.succ.inj (Nat.succ.inj h)))
      rw [h0, h1, h2]
      rfl

/-- `download`. -/
def downloadName : List Nat := [100, 111, 119, 110, 108, 111, 97, 100]

/-- The file name a download is written under, from the suggested name (`allow`) or the guid
    (`allowAndName`). -/
def finalName (name : List Nat) : List Nat :=
  match fallbackList (sanitize name) with
  | true => downloadName
  | false => sanitize name

/-- No sanitized byte is unsafe. -/
theorem nameByte_safe (b : Nat) : unsafeByte (nameByte b) = false := by
  unfold nameByte
  cases h : unsafeByte b with
  | true => rfl
  | false => exact h

theorem sanitize_safe : ∀ (l : List Nat) (b : Nat), b ∈ sanitize l → unsafeByte b = false
  | [], _, h => nomatch h
  | a :: l, b, h => by
      cases h with
      | head _ => exact nameByte_safe a
      | tail _ hm => exact sanitize_safe l b hm

def allSafe : List Nat → Bool
  | [] => true
  | b :: l => !unsafeByte b && allSafe l

theorem allSafe_mem : ∀ (l : List Nat) (b : Nat), allSafe l = true → b ∈ l → unsafeByte b = false
  | [], _, _, h => nomatch h
  | a :: l, b, ha, h => by
      have ha' := (and_true_iff _ _).mp ha
      cases h with
      | head _ =>
          cases hu : unsafeByte a with
          | false => rfl
          | true => rw [hu] at ha'; exact Bool.noConfusion ha'.1
      | tail _ hm => exact allSafe_mem l b ha'.2 hm

theorem downloadName_safe (b : Nat) (h : b ∈ downloadName) : unsafeByte b = false :=
  allSafe_mem downloadName b rfl h

/-- Every byte of the written name is safe: no `/`, no `\`, no NUL, no control byte. -/
theorem finalName_safe (name : List Nat) (b : Nat) (h : b ∈ finalName name) :
    unsafeByte b = false := by
  unfold finalName at h
  revert h
  cases fallbackList (sanitize name) with
  | true => exact downloadName_safe b
  | false => exact sanitize_safe name b

theorem slash_unsafe : unsafeByte 47 = true := rfl

theorem backslash_unsafe : unsafeByte 92 = true := rfl

theorem nul_unsafe : unsafeByte 0 = true := rfl

/-- The written name never needs the fallback: it is not empty, `.` or `..`. -/
theorem finalName_not_fallback (name : List Nat) : fallbackList (finalName name) = false := by
  unfold finalName
  cases h : fallbackList (sanitize name) with
  | true => rfl
  | false => exact h

/-- So the written name is one path component inside `downloadPath`: it is not empty, not `.`,
    not `..`, and has no separator. -/
theorem finalName_component (name : List Nat) :
    finalName name ≠ [] ∧ finalName name ≠ [46] ∧ finalName name ≠ [46, 46] ∧
      (∀ b, b ∈ finalName name → b ≠ 47 ∧ b ≠ 92) := by
  have hf := finalName_not_fallback name
  refine ⟨fun e => ?_, fun e => ?_, fun e => ?_, fun b hb => ⟨fun e => ?_, fun e => ?_⟩⟩
  · rw [e] at hf; exact Bool.noConfusion hf
  · rw [e] at hf; exact Bool.noConfusion hf
  · rw [e] at hf; exact Bool.noConfusion hf
  · have hs := finalName_safe name b hb
    rw [e] at hs
    exact Bool.noConfusion hs
  · have hs := finalName_safe name b hb
    rw [e] at hs
    exact Bool.noConfusion hs

/-! ### Download progress -/

/-- `cdp_download_progress`: 0 `inProgress`, 1 `completed`, 2 `canceled`. -/
def progressCode (received total : Nat) (finished canceled : Bool) : Nat :=
  match canceled, finished with
  | true, _ => 2
  | false, false => 0
  | false, true =>
      match decide (total = 0) || decide (received = total) with
      | true => 1
      | false => 2

/-- A completed download finished, was not canceled, and received its whole body. -/
theorem completed_whole (received total : Nat) (finished canceled : Bool)
    (h : progressCode received total finished canceled = 1) :
    finished = true ∧ canceled = false ∧ (total = 0 ∨ received = total) := by
  unfold progressCode at h
  revert h
  cases canceled <;> cases finished
  · exact fun h => Nat.noConfusion h
  · cases hw : (decide (total = 0) || decide (received = total)) with
    | true =>
        intro _
        refine ⟨rfl, rfl, ?_⟩
        cases (or_true_iff _ _).mp hw with
        | inl h0 => exact Or.inl (of_decide_eq_true h0)
        | inr h1 => exact Or.inr (of_decide_eq_true h1)
    | false => exact fun h => Nat.noConfusion (Nat.succ.inj h)
  · exact fun h => Nat.noConfusion (Nat.succ.inj h)
  · exact fun h => Nat.noConfusion (Nat.succ.inj h)

/-- A short body is never reported completed. -/
theorem short_body_not_completed (received total : Nat) (finished canceled : Bool)
    (h0 : total ≠ 0) (hs : received ≠ total) : progressCode received total finished canceled ≠ 1 :=
  fun h => (completed_whole received total finished canceled h).2.2.elim h0 hs

/-- A canceled download is reported canceled. -/
theorem canceled_reported (received total : Nat) (finished : Bool) :
    progressCode received total finished true = 2 := rfl

inductive DlState where
  | inProgress
  | completed
  | canceled

def DlState.ofCode : Nat → DlState
  | 0 => .inProgress
  | 1 => .completed
  | _ => .canceled

/-- The reported state moves only out of `inProgress`. -/
def advance (s : DlState) (code : Nat) : DlState :=
  match s with
  | .inProgress => DlState.ofCode code
  | .completed => .completed
  | .canceled => .canceled

/-- A download that ended is never reported again with another state. -/
theorem completed_final (code : Nat) : advance .completed code = .completed := rfl

theorem canceled_final (code : Nat) : advance .canceled code = .canceled := rfl

/-! ### `Network.setCacheDisabled` -/

/-- Whether a stored response may be selected: not with the cache disabled, and (as before) not
    on a proxied or credentialed request. -/
def readAllowed (disabled proxied credentialed : Bool) : Bool :=
  !disabled && !proxied && !credentialed

/-- Whether the response may be stored: the Fetch `reload` mode still stores, so the flag does
    not take part. -/
def writeAllowed (_disabled proxied credentialed cacheable : Bool) : Bool :=
  !proxied && !credentialed && cacheable

/-- `cdp_cache_request_headers`: bit 0 append `Pragma: no-cache`, bit 1 append `Cache-Control:
    no-cache`, each only when the request has no such header. -/
def noCacheHeaders (disabled hasPragma hasCacheControl : Bool) : Nat :=
  match disabled with
  | false => 0
  | true =>
      (match hasPragma with
        | true => 0
        | false => 1) +
      (match hasCacheControl with
        | true => 0
        | false => 2)

/-- What the cache holds for a request. -/
inductive Entry where
  | absent
  | fresh
  | staleWithValidators
  | staleWithoutValidators

/-- What the fetcher does. -/
inductive Action where
  | network
  | serveStored
  | revalidate

def action (disabled proxied credentialed : Bool) (e : Entry) : Action :=
  match readAllowed disabled proxied credentialed with
  | false => .network
  | true =>
      match e with
      | .absent => .network
      | .fresh => .serveStored
      | .staleWithValidators => .revalidate
      | .staleWithoutValidators => .network

/-- With the cache disabled every request goes to the network unconditionally: no stored
    response is served and no stored validator is sent. -/
theorem disabled_goes_to_network (proxied credentialed : Bool) (e : Entry) :
    action true proxied credentialed e = .network := rfl

/-- The flag does not change what is stored. -/
theorem disabled_still_stores (proxied credentialed cacheable : Bool) :
    writeAllowed true proxied credentialed cacheable =
      writeAllowed false proxied credentialed cacheable := rfl

/-- With the cache enabled a fresh entry is served (the cache is in front of the session). -/
theorem enabled_serves_fresh : action false false false .fresh = .serveStored := rfl

/-- A disabled cache sends both `no-cache` headers on a request that has neither. -/
theorem disabled_adds_headers : noCacheHeaders true false false = 3 := rfl

/-- The headers are added only with the cache disabled. -/
theorem enabled_adds_nothing (hasPragma hasCacheControl : Bool) :
    noCacheHeaders false hasPragma hasCacheControl = 0 := rfl

/-- A header the request already has is never added again. -/
theorem present_headers_kept : noCacheHeaders true true true = 0 := rfl

/-- Proxied and credentialed requests still never touch the cache. -/
theorem proxied_never_reads (disabled credentialed : Bool) :
    readAllowed disabled true credentialed = false := by
  cases disabled <;> rfl

theorem credentialed_never_reads (disabled proxied : Bool) :
    readAllowed disabled proxied true = false := by
  cases disabled <;> cases proxied <;> rfl

/-! ### `Performance` -/

inductive Metric where
  | timestamp
  | documents
  | frames
  | jsEventListeners
  | nodes
  | layoutCount
  | recalcStyleCount
  | layoutDuration
  | recalcStyleDuration
  | scriptDuration
  | taskDuration
  | jsHeapUsedSize
  | jsHeapTotalSize

def Metric.code : Metric → Nat
  | .timestamp => 0
  | .documents => 1
  | .frames => 2
  | .jsEventListeners => 3
  | .nodes => 4
  | .layoutCount => 5
  | .recalcStyleCount => 6
  | .layoutDuration => 7
  | .recalcStyleDuration => 8
  | .scriptDuration => 9
  | .taskDuration => 10
  | .jsHeapUsedSize => 11
  | .jsHeapTotalSize => 12

/-- The metrics `getMetrics` reports, in this order. -/
def reported : List Metric :=
  [.timestamp, .documents, .frames, .jsEventListeners, .nodes, .layoutCount, .recalcStyleCount,
    .layoutDuration, .recalcStyleDuration, .scriptDuration, .taskDuration, .jsHeapUsedSize,
    .jsHeapTotalSize]

/-- `Performance.getMetrics`: the metrics while enabled, an empty list otherwise. -/
def metricsResult (enabled : Bool) : List Metric :=
  match enabled with
  | true => reported
  | false => []

theorem reported_ranked : ranked Metric.code reported = true := rfl

/-- No metric is reported twice. -/
theorem reported_unique (l1 l2 : List Metric) (m : Metric) (h : reported = l1 ++ m :: l2)
    (hm : m ∈ l2) : False := by
  have hr := reported_ranked
  rw [h] at hr
  exact ranked_unique Metric.code l1 l2 m hr hm

def memMetric (m : Metric) : List Metric → Bool
  | [] => false
  | x :: l => decide (x.code = m.code) || memMetric m l

/-- Every metric Puppeteer's `Page.metrics()` reads is reported while enabled. -/
theorem reported_complete (m : Metric) : memMetric m (metricsResult true) = true := by
  cases m <;> rfl

theorem disabled_reports_nothing : metricsResult false = [] := rfl

/-- One snapshot of the values (counts as counted, times in microseconds). -/
structure Snapshot where
  timestamp : Nat
  documents : Nat
  frames : Nat
  jsEventListeners : Nat
  nodes : Nat
  layoutCount : Nat
  recalcStyleCount : Nat
  layoutDuration : Nat
  recalcStyleDuration : Nat
  scriptDuration : Nat
  taskDuration : Nat
  jsHeapUsedSize : Nat
  jsHeapTotalSize : Nat

/-- What a snapshot of a target with a loaded document satisfies: one frame at least, each
    frame has its document, each document is a node, and the used heap is part of the
    heap. -/
def consistent (s : Snapshot) : Bool :=
  decide (1 ≤ s.frames) && decide (s.frames ≤ s.documents) && decide (s.documents ≤ s.nodes) &&
    decide (s.jsHeapUsedSize ≤ s.jsHeapTotalSize)

/-- Within one enabled period the clock and every cumulative counter never go back. -/
def later (a b : Snapshot) : Bool :=
  decide (a.timestamp ≤ b.timestamp) && decide (a.layoutCount ≤ b.layoutCount) &&
    decide (a.recalcStyleCount ≤ b.recalcStyleCount) &&
    decide (a.layoutDuration ≤ b.layoutDuration) &&
    decide (a.recalcStyleDuration ≤ b.recalcStyleDuration) &&
    decide (a.scriptDuration ≤ b.scriptDuration) && decide (a.taskDuration ≤ b.taskDuration)

/-- The largest `u64`. -/
def u64Max : Nat := 18446744073709551615

/-- `cdp_perf_counter_step`: a counter grows (saturating) only while enabled. -/
def counterStep (enabled : Bool) (acc inc : Nat) : Nat :=
  match enabled with
  | false => acc
  | true =>
      match decide (acc + inc ≤ u64Max) with
      | true => acc + inc
      | false => u64Max

/-- A counter never goes back. -/
theorem counterStep_monotone (enabled : Bool) (acc inc : Nat) (h : acc ≤ u64Max) :
    acc ≤ counterStep enabled acc inc := by
  unfold counterStep
  cases enabled with
  | false => exact Nat.le_refl acc
  | true =>
      cases decide (acc + inc ≤ u64Max) with
      | true => exact Nat.le_add_right acc inc
      | false => exact h

/-- A counter stays a `u64`. -/
theorem counterStep_bounded (enabled : Bool) (acc inc : Nat) (h : acc ≤ u64Max) :
    counterStep enabled acc inc ≤ u64Max := by
  unfold counterStep
  cases enabled with
  | false => exact h
  | true =>
      cases hd : decide (acc + inc ≤ u64Max) with
      | true => exact of_decide_eq_true hd
      | false => exact Nat.le_refl u64Max

/-- A disabled agent counts nothing. -/
theorem disabled_counts_nothing (acc inc : Nat) : counterStep false acc inc = acc := rfl

/-- An enabled agent counts what happened. -/
theorem enabled_counts (acc inc : Nat) (h : acc + inc ≤ u64Max) :
    counterStep true acc inc = acc + inc := by
  unfold counterStep
  rw [decide_eq_true h]

/-! ### Entry streams: `Log` and `Audits` -/

/-- One session's view of a page-wide store: whether the domain is enabled, the stored entries
    (oldest first), and what the session has been sent (in order). -/
structure Stream where
  enabled : Bool
  buffer : List Nat
  sent : List Nat

/-- `cdp_stream_enable_replays`: `enable` replays only when the domain was off. -/
def enableReplays (wasEnabled : Bool) : Bool := !wasEnabled

/-- `cdp_stream_evicts`: the store is full, so its oldest entry goes before a new one. -/
def evicts (len cap : Nat) : Bool := decide (cap ≤ len)

/-- The store's capacity. -/
def storeCap : Nat := 1000

def dropHead : List Nat → List Nat
  | [] => []
  | _ :: l => l

def push (cap : Nat) (buf : List Nat) (e : Nat) : List Nat :=
  match evicts buf.length cap with
  | true => dropHead buf ++ [e]
  | false => buf ++ [e]

def enable (s : Stream) : Stream :=
  match enableReplays s.enabled with
  | true => ⟨true, s.buffer, s.sent ++ s.buffer⟩
  | false => s

def disable (s : Stream) : Stream := ⟨false, s.buffer, s.sent⟩

/-- A new entry: stored, and sent at once while enabled. -/
def add (cap : Nat) (s : Stream) (e : Nat) : Stream :=
  ⟨s.enabled, push cap s.buffer e,
    match s.enabled with
    | true => s.sent ++ [e]
    | false => s.sent⟩

def addAll (cap : Nat) : Stream → List Nat → Stream
  | s, [] => s
  | s, e :: es => addAll cap (add cap s e) es

/-- Nothing is sent while disabled. -/
theorem disabled_sends_nothing (cap : Nat) (s : Stream) (h : s.enabled = false) (e : Nat) :
    (add cap s e).sent = s.sent := by
  unfold add
  rw [h]

/-- An entry is sent at once while enabled, after everything sent before. -/
theorem enabled_sends (cap : Nat) (s : Stream) (h : s.enabled = true) (e : Nat) :
    (add cap s e).sent = s.sent ++ [e] := by
  unfold add
  rw [h]

/-- `enable` replays the store, in order. -/
theorem enable_replays (s : Stream) (h : s.enabled = false) :
    (enable s).sent = s.sent ++ s.buffer := by
  unfold enable enableReplays
  rw [h]
  rfl

/-- A second `enable` replays nothing. -/
theorem enable_idempotent (s : Stream) : enable (enable s) = enable s := by
  cases s with
  | mk en b st => cases en <;> rfl

theorem add_keeps_enabled (cap : Nat) (s : Stream) (e : Nat) : (add cap s e).enabled = s.enabled :=
  rfl

theorem enable_enabled (s : Stream) : (enable s).enabled = true := by
  cases s with
  | mk en b st => cases en <;> rfl

theorem addAll_enabled_sent (cap : Nat) :
    ∀ (s : Stream) (es : List Nat), s.enabled = true → (addAll cap s es).sent = s.sent ++ es
  | s, [], _ => (append_nil' s.sent).symm
  | s, e :: es, h => by
      show (addAll cap (add cap s e) es).sent = s.sent ++ e :: es
      rw [addAll_enabled_sent cap (add cap s e) es h, enabled_sends cap s h e,
        append_assoc']
      rfl

theorem addAll_disabled_sent (cap : Nat) :
    ∀ (s : Stream) (es : List Nat), s.enabled = false → (addAll cap s es).sent = s.sent
  | _, [], _ => rfl
  | s, e :: es, h => by
      show (addAll cap (add cap s e) es).sent = s.sent
      rw [addAll_disabled_sent cap (add cap s e) es h, disabled_sends_nothing cap s h e]

/-- One enabled period: after `enable`, a session has been sent what it had, the store at
    enable time, and each later entry once, in order. -/
theorem enabled_period (cap : Nat) (s : Stream) (h : s.enabled = false) (es : List Nat) :
    (addAll cap (enable s) es).sent = s.sent ++ s.buffer ++ es := by
  rw [addAll_enabled_sent cap (enable s) es (enable_enabled s), enable_replays s h]

/-- While disabled nothing is sent, however many entries arrive. -/
theorem disabled_period (cap : Nat) (s : Stream) (h : s.enabled = false) (es : List Nat) :
    (addAll cap s es).sent = s.sent :=
  addAll_disabled_sent cap s es h

/-- The store never grows past its capacity. -/
theorem push_bounded (cap : Nat) (buf : List Nat) (e : Nat) (hc : 1 ≤ cap)
    (hb : buf.length ≤ cap) : (push cap buf e).length ≤ cap := by
  unfold push evicts
  cases hd : decide (cap ≤ buf.length) with
  | true =>
      have hge : cap ≤ buf.length := of_decide_eq_true hd
      cases buf with
      | nil => exact absurd (Nat.le_trans hc hge) (Nat.not_succ_le_zero 0)
      | cons a l =>
          show (l ++ [e]).length ≤ cap
          rw [length_snoc]
          exact hb
  | false =>
      have hlt : ¬ cap ≤ buf.length := of_decide_eq_false hd
      rw [length_snoc]
      exact Nat.lt_of_not_le hlt

theorem add_bounded (s : Stream) (e : Nat) (hb : s.buffer.length ≤ storeCap) :
    (add storeCap s e).buffer.length ≤ storeCap :=
  push_bounded storeCap s.buffer e (Nat.le_of_ble_eq_true rfl) hb

/-! ### `Log` sources -/

inductive LogSource where
  | xml
  | javascript
  | network
  | storage
  | appcache
  | rendering
  | security
  | deprecation
  | worker
  | violation
  | intervention
  | recommendation
  | other
  | consoleApi
  | exception

def LogSource.code : LogSource → Nat
  | .xml => 0
  | .javascript => 1
  | .network => 2
  | .storage => 3
  | .appcache => 4
  | .rendering => 5
  | .security => 6
  | .deprecation => 7
  | .worker => 8
  | .violation => 9
  | .intervention => 10
  | .recommendation => 11
  | .other => 12
  | .consoleApi => 13
  | .exception => 14

def LogSource.ofCode : Nat → Option LogSource
  | 0 => some .xml
  | 1 => some .javascript
  | 2 => some .network
  | 3 => some .storage
  | 4 => some .appcache
  | 5 => some .rendering
  | 6 => some .security
  | 7 => some .deprecation
  | 8 => some .worker
  | 9 => some .violation
  | 10 => some .intervention
  | 11 => some .recommendation
  | 12 => some .other
  | 13 => some .consoleApi
  | 14 => some .exception
  | _ => none

theorem LogSource.ofCode_code : ∀ s : LogSource, LogSource.ofCode s.code = some s
  | .xml => rfl
  | .javascript => rfl
  | .network => rfl
  | .storage => rfl
  | .appcache => rfl
  | .rendering => rfl
  | .security => rfl
  | .deprecation => rfl
  | .worker => rfl
  | .violation => rfl
  | .intervention => rfl
  | .recommendation => rfl
  | .other => rfl
  | .consoleApi => rfl
  | .exception => rfl

/-- Whether a message is a `Log` entry: console API calls and uncaught exceptions are Runtime
    events. -/
def isLogEntry : LogSource → Bool
  | .xml => true
  | .javascript => true
  | .network => true
  | .storage => true
  | .appcache => true
  | .rendering => true
  | .security => true
  | .deprecation => true
  | .worker => true
  | .violation => true
  | .intervention => true
  | .recommendation => true
  | .other => true
  | .consoleApi => false
  | .exception => false

/-- `cdp_log_entry`: an unknown code is not an entry. -/
def logEntryCode (source : Nat) : Bool :=
  match LogSource.ofCode source with
  | some s => isLogEntry s
  | none => false

theorem logEntryCode_spec (s : LogSource) : logEntryCode s.code = isLogEntry s := by
  unfold logEntryCode
  rw [LogSource.ofCode_code]

/-- A console API call is never a `Log` entry (Puppeteer would report it twice). -/
theorem console_not_log : logEntryCode LogSource.consoleApi.code = false := rfl

/-- An uncaught exception is never a `Log` entry. -/
theorem exception_not_log : logEntryCode LogSource.exception.code = false := rfl

/-- Every CDP `LogEntry.source` is an entry. -/
theorem cdp_sources_logged (n : Nat) (h : n < 13) : logEntryCode n = true := by
  match n with
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | 6 => rfl
  | 7 => rfl
  | 8 => rfl
  | 9 => rfl
  | 10 => rfl
  | 11 => rfl
  | 12 => rfl
  | m + 13 => exact absurd h (Nat.not_lt_of_le (Nat.le_add_left 13 m))

/-! ### `Audits` issues: mixed content and cookies -/

/-- `cdp_mixed_content`: 0 not mixed, 1 automatically upgraded, 2 blocked. -/
def mixedStatus (clientSecure urlTrustworthy topLevel upgradeable hostIsIp : Bool) : Nat :=
  match clientSecure && !urlTrustworthy && !topLevel with
  | false => 0
  | true =>
      match upgradeable && !hostIsIp with
      | true => 1
      | false => 2

/-- An issue is reported exactly for a mixed request. -/
def mixedIssue (status : Nat) : Bool := !decide (status = 0)

/-- A top-level navigation is never mixed content. -/
theorem top_level_not_mixed (cs ut up ip : Bool) : mixedStatus cs ut true up ip = 0 := by
  cases cs <;> cases ut <;> rfl

/-- A potentially trustworthy URL is never mixed content. -/
theorem trustworthy_not_mixed (cs tl up ip : Bool) : mixedStatus cs true tl up ip = 0 := by
  cases cs <;> rfl

/-- An insecure client never has mixed content. -/
theorem insecure_client_not_mixed (ut tl up ip : Bool) : mixedStatus false ut tl up ip = 0 := rfl

/-- A mixed request is always upgraded or blocked, never loaded as it is, and is reported. -/
theorem mixed_resolved (up ip : Bool) :
    (mixedStatus true false false up ip = 1 ∨ mixedStatus true false false up ip = 2) ∧
      mixedIssue (mixedStatus true false false up ip) = true := by
  cases up <;> cases ip <;> first | exact ⟨Or.inl rfl, rfl⟩ | exact ⟨Or.inr rfl, rfl⟩

/-- Only an upgradeable request to a host name is upgraded; everything else mixed is
    blocked. -/
theorem upgrade_only_upgradeable (ip : Bool) : mixedStatus true false false false ip = 2 := by
  cases ip <;> rfl

theorem ip_host_blocked (up : Bool) : mixedStatus true false false up true = 2 := by
  cases up <;> rfl

theorem upgradeable_upgraded : mixedStatus true false false true false = 1 := rfl

/-- `cdp_cookie_verdict`: 0 store, 1 exclude (`ExcludeSameSiteNoneInsecure`), 2 exclude (a
    secure-only cookie from an insecure origin). -/
def cookieVerdict (secure sameSiteNone originSecure : Bool) : Nat :=
  match secure && !originSecure with
  | true => 2
  | false =>
      match sameSiteNone && !secure with
      | true => 1
      | false => 0

/-- A cookie issue is reported exactly for `ExcludeSameSiteNoneInsecure`. -/
def cookieIssue (verdict : Nat) : Bool := decide (verdict = 1)

/-- `SameSite=None` without `Secure` is never stored, and is reported. -/
theorem samesite_none_insecure_excluded (originSecure : Bool) :
    cookieVerdict false true originSecure = 1 ∧ cookieIssue (cookieVerdict false true originSecure)
      = true := by
  cases originSecure <;> exact ⟨rfl, rfl⟩

/-- A `Secure` cookie from an insecure origin is never stored. -/
theorem secure_from_insecure_excluded (sameSiteNone : Bool) :
    cookieVerdict true sameSiteNone false = 2 := rfl

/-- A cookie that is stored raises no issue. -/
theorem stored_no_issue (secure sameSiteNone originSecure : Bool)
    (h : cookieVerdict secure sameSiteNone originSecure = 0) :
    cookieIssue (cookieVerdict secure sameSiteNone originSecure) = false := by
  rw [h]
  rfl

/-- A secure `SameSite=None` cookie from a secure origin is stored. -/
theorem secure_samesite_none_stored : cookieVerdict true true true = 0 := rfl

/-- A cookie stored is neither of the excluded kinds. -/
theorem stored_is_allowed (secure sameSiteNone originSecure : Bool)
    (h : cookieVerdict secure sameSiteNone originSecure = 0) :
    (secure = true → originSecure = true) ∧ (sameSiteNone = true → secure = true) := by
  revert h
  cases secure <;> cases sameSiteNone <;> cases originSecure <;>
    first
      | exact fun _ => ⟨fun h => Bool.noConfusion h, fun h => Bool.noConfusion h⟩
      | exact fun _ => ⟨fun _ => rfl, fun _ => rfl⟩
      | exact fun _ => ⟨fun h => Bool.noConfusion h, fun _ => rfl⟩
      | exact fun _ => ⟨fun _ => rfl, fun h => Bool.noConfusion h⟩
      | exact fun h => Nat.noConfusion h
      | exact fun h => Nat.noConfusion (Nat.succ.inj h)

end HeldCdp

/-! ## Grid layout: track sizing and item placement (CSS Grid Layout 1) (G1)

`src/layout*` has no grid layout: `display: grid` is laid out as a block and `inline-grid` as an
inline block. This section states, before any implementation, what the grid code must compute
in integer layout units, and as theorems what must never happen: a flexible track below its
base size, an fr distribution that is not proportional to the flex factors (to within one
unit), that takes more than the free space, or that leaves free space undistributed when the
flexible tracks' factors reach `1fr`; a gutter missing or doubled between two tracks or areas;
an auto-placed item sharing a cell with another item; the auto-placement cursor moving
backwards; an item placed twice or not at all; an area outside the implicit grid's columns; an
aligned item leaving an area it fits in.

Sources, each read as the rule it states:
* CSS Grid 1, 7.2 (`grid-template-columns`/`-rows`): fixed lengths, percentages ("If the size
  of the grid container depends on the size of its tracks, then the <percentage> must be
  treated as auto"), `fr` ("a flexible length ... `minmax(auto, <flex>)`"), `minmax()`,
  `auto`, `repeat()`; 7.2.3.2 (`auto-fill`, `auto-fit`): "the number of repetitions is the
  largest possible positive integer that does not cause the grid to overflow the content box
  of its grid container (treating each track as its max track sizing function if that is
  definite or as its minimum track sizing function otherwise, and taking gap into account);
  if any number of repetitions would overflow, then 1 repetition", each track size floored at
  1px for this count.
* CSS Grid 1, 8.3 and 8.3.1 (line-based placement and conflict handling): an integer counts
  lines from the explicit grid's start edge, a negative one from its end edge, lines past the
  explicit grid being implicit; "If the placement for a grid item contains two lines, and the
  start line is further end-ward than the end line, swap the two lines. If the start line is
  equal to the end line, remove the end line."; "If the placement contains two spans, remove
  the one contributed by the end grid-placement property."; `auto` spans one track.
* CSS Grid 1, 8.5 (grid item placement algorithm), `grid-auto-flow: row` and `column`, sparse:
  step 1 places items with a definite position in both axes; step 2 places the items locked to
  a row at "the earliest (smallest positive index) line index that ensures this item's grid
  area will not overlap any occupied grid cells and that is past any grid items previously
  placed in this row by this step"; step 3 sizes the implicit grid's columns; step 4 walks the
  auto-placement cursor (the definite-column case: "If this is less than the previous column
  position of the cursor, increment the row position by 1"; the automatic case: "Increment the
  column position ... until either this item's grid area does not overlap any occupied grid
  cells, or the cursor's column position, plus the item's column span, overflow the number of
  columns in the implicit grid ... Otherwise, increment the auto-placement cursor's row
  position ... set its column position to the start-most column line").
* CSS Grid 1, 11.1 and 12.1: "For the purpose of track sizing, each gutter is treated as an
  extra, empty, fixed-size track of the specified size"; CSS Box Alignment 3, 8.1 and 8.3:
  `gap` is the gutter between adjacent tracks, a percentage resolving against the content box
  (zero when it is indefinite).
* CSS Grid 1, 12.4 (initialize track sizes): fixed functions give the initial base size and
  growth limit, intrinsic ones zero and infinity, "If the growth limit is less than the base
  size, increase the growth limit to match the base size"; 12.5 step 2 (items spanning one
  track: min-content, max-content and `auto` minimums, min-content and `auto`/max-content
  maximums), step 4 (an item in a flexible track raises its `auto` minimum), step 5 ("If any
  track still has an infinite growth limit ... set its growth limit to its base size");
  12.6 ("If the free space is positive, distribute it equally to the base sizes of all tracks,
  freezing tracks as they reach their growth limits (and continuing to grow the unfrozen tracks
  as needed)"); 12.7 (expand flexible tracks: "If the free space is zero ... The used flex
  fraction is zero. Otherwise, if the free space is a definite length: The used flex fraction
  is the result of finding the size of an fr using all of the grid tracks and a space to fill
  of the available grid space. Otherwise, if the free space is an indefinite length: The used
  flex fraction is the maximum of: For each flexible track, if the flexible track's flex factor
  is greater than one, the result of dividing the track's base size by its flex factor;
  otherwise, the track's base size. For each grid item that crosses a flexible track, the result
  of finding the size of an fr using all the grid tracks that the item crosses and a space to
  fill of the item's max-content contribution."; "For each flexible track, if the product of
  the used flex fraction and the track's flex factor is greater than the track's base size, set
  its base size to that product."); 12.7.1 (find the size of an fr: leftover space, flex factor
  sum floored at one, hypothetical fr size, "If the product of the hypothetical fr size and a
  flexible track's flex factor is less than the track's base size, restart this algorithm
  treating all such tracks as inflexible"); 12.8 (stretch `auto` tracks: "dividing any
  remaining positive, definite free space equally amongst them").
* CSS Box Alignment 3, 4.4 (overflow alignment), 6.1 to 6.3 (`justify-self`, `align-self`,
  `justify-items`, `align-items`): `auto` defers to the container's `*-items`; `normal` behaves
  as `stretch` for grid items without a preferred aspect ratio and as `start` otherwise;
  `stretch` applies to an `auto` size; `start`, `end`, `center` place the margin box in the
  grid area.
* Chromium `LayoutUnit`: lengths in 1/64 px.

Deliberate readings:
* Lengths are layout units of 1/64 px; flex factors are millionths of `1fr` (`Flex.factorOne`),
  percentages millionths of their basis (`pctOne`), each CSS number rounded to the nearest
  millionth; a percentage is rounded down to a unit.
* A flex fraction is the exact ratio `(L, T)`: a track with flex factor `w` takes `L * w / T`
  units. All of 12.7.1's comparisons are made on exact products, so whether a track is treated
  as inflexible never depends on rounding. With a definite free space the shares of the leftover
  space are cumulative-rounded in track order (`Flex.shareOf`, halves up), so they add up to the
  distributed space exactly; Chromium carries the rounding remainder from track to track, the
  two differ by less than one unit per track. With an indefinite free space each track's share
  is rounded on its own.
* 12.7.1's restarts run at most once per track (`frSolve_stable`); the result is a fixed point
  of its step 4 (`fr_find_fixed_point`), and restarts never raise the hypothetical fr size
  (`round_ratio`), so a track treated as inflexible stays below its share.
* 12.6 is `Flex.resolveLine` over the tracks with equal flex factors, each track's base size as
  its flex base size and min, its growth limit as its max: equal shares with freezing at the
  limits, cumulative-rounded.
* 12.8 divides the free space by cumulative rounding over the `auto` tracks, so the shares add
  up to it exactly and differ by at most one unit.
* 12.5 is stated for items spanning one track; items spanning several tracks (12.5 step 3,
  "distribute extra space") are not specified here.
* `auto-fit` collapses its empty repetitions (7.2.3.2); this section specifies only the count
  `autoRepeat`, shared by `auto-fill` and `auto-fit`.
* Line numbers are resolved into one coordinate from the implicit grid's first line, which lies
  `origin` lines before the explicit grid's first line; production takes the origin large enough
  that every line resolves (`lineDeficit`, `axisDeficit`). Named lines and `grid-template-areas`
  are not specified here.
* Auto-placement is sparse (`grid-auto-flow: dense` is not specified); column flow is row flow
  with rows and columns exchanged (`placeCols`). Items are given in order-modified document
  order.
* Overflow alignment defaults to unsafe (Chromium); `center` halves the free space rounding
  toward zero. Direction-relative keywords are mapped for a left-to-right, top-to-bottom grid;
  `baseline` is read as `start`.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production calls;
`MoliProofs.lean` proves each equal to its field function here. The loops (over tracks, items,
restarts of 12.7.1 and the searches of 8.5) stay in Rust and are exactly the recursions
`frFind`, `frShares`, `stretch`, `starts`, `firstFrom`, `step1`, `step2` and `step4` below.
Lengths are `u64` units; ratios, factors and leftover space are at most `Flex.freeCap` (`u32`),
so every product fits `u64`.
* `grid_len(pct: bool, value: u64, definite: bool, basis: u64) -> (bool, u64)` is `lenFields`
  (`gapOf` is its value).
* `grid_track_init(min_kind: u8, min_val: u64, max_kind: u8, max_val: u64) -> (u64, bool, u64)`
  is `initFields`.
* `grid_track_contribute(min_kind: u8, max_kind: u8, base: u64, has_limit: bool, limit: u64,
  minimum: u64, min_c: u64, max_c: u64) -> (u64, bool, u64)` is `contributeFields`.
* `grid_track_limit(base: u64, has_limit: bool, limit: u64) -> u64` is `limitFields`.
* `grid_fr_leftover(space: u64, used: u64) -> u64` is `leftoverOf` (`leftover`).
* `grid_fr_total(flex_sum: u64) -> u64` is `frTotal`.
* `grid_fr_violates(leftover: u32, total: u32, base: u32, flex: u32, frozen: bool) -> bool` is
  `violatesOf` (`violates`).
* `grid_fr_size(frozen: bool, base: u64, share: u64) -> u64` is `frSizeOf`, the size
  `frShares` gives one track, the share coming from `flex_share` (`Flex.shareFields`).
* `grid_ratio_le(n1: u32, d1: u32, n2: u32, d2: u32) -> bool` is `ratioLe`.
* `grid_fr_apply(base: u64, n: u32, d: u32, flex: u32) -> u64` is `frApply`.
* `grid_next_start(start: u64, size: u64, gap: u64) -> u64` is `nextStart`, one step of
  `starts`.
* `grid_span_size(sum: u64, n: u32, gap: u64) -> u64` is `spanSizeOf` (`spanSize` given the sum
  of the spanned sizes).
* `grid_auto_repeat(avail: u64, gap: u64, base: u64, unit: u64) -> u64` is `autoRepeat`.
* `grid_line(origin: u32, lines: u32, neg: bool, k: u32) -> (bool, u32)` is `lineFields`.
* `grid_axis_place(start_kind: u8, start_val: u32, end_kind: u8, end_val: u32)
  -> (bool, u32, u32)` is `placeFields`; `grid_axis_deficit` with the same arguments
  `-> u32` is `deficitFields`.
* `grid_meet(a: u32, n: u32, b: u32, m: u32) -> bool` is `meet`.
* `grid_fits(c: u32, n: u32, cols: u32) -> bool` is `fitsCols`, the column test of `fitAt`.
* `grid_row_from(r0: u32, c0: u32, r: u32) -> u32` is `rowFrom`.
* `grid_locked_start(cs: u32, r: u32, c: u32) -> u32` is `lockedStart`.
* `grid_max(a: u64, b: u64) -> u64` is `maxN` (`rowEnd`, `colEnd`, `needCols`,
  `implicitCols`).
* `grid_self_mode(self_code: u8, items_code: u8) -> u8` is `selfMode`.
* `grid_stretches(mode: u8, auto_size: bool, ratio: bool) -> bool` is `stretches`.
* `grid_align_offset(mode: u8, safe: bool, area: u64, size: u64) -> (bool, u64)` is
  `alignOffset`.
12.6 and 12.8 reuse the flex kernels (`flex_clamp`, `flex_free`, `flex_limit_free`,
`flex_raw_weight`, `flex_reduce`, `flex_share`, `flex_target`, `flex_freeze`).
-/
namespace Grid

/-! ### Arithmetic facts (no `propext`) -/

theorem mul_assoc' (a b c : Nat) : a * b * c = a * (b * c) := by
  induction c with
  | zero => rfl
  | succ k ih => rw [Nat.mul_succ, Nat.mul_succ, ih, Nat.mul_add]

theorem mul_right_comm' (a b c : Nat) : a * b * c = a * c * b := by
  rw [mul_assoc', Nat.mul_comm b c, ← mul_assoc']

theorem lt_of_mul_lt_mul_right' {a b c : Nat} (h : a * c < b * c) : a < b :=
  Nat.lt_of_not_le (fun hba => Nat.not_le_of_gt h (Nat.mul_le_mul_right c hba))

theorem le_of_mul_le_mul_right' {a b c : Nat} (hc : 0 < c) (h : a * c ≤ b * c) : a ≤ b :=
  Nat.le_of_not_lt (fun hlt => Nat.not_le_of_gt (Nat.mul_lt_mul_of_pos_right hlt hc) h)

theorem mul_lt_mul_right' {a b c : Nat} (hc : 0 < c) (h : a < b) : a * c < b * c :=
  Nat.mul_lt_mul_of_pos_right h hc

theorem sub_sub' (a b c : Nat) : a - b - c = a - (b + c) := by
  induction c with
  | zero => rfl
  | succ k ih => rw [← Nat.add_assoc, Nat.sub_succ, Nat.sub_succ, ih]

theorem add_sub_of_le' {a b : Nat} (h : a ≤ b) : a + (b - a) = b := by
  rw [Nat.add_comm]; exact Arith.sub_add_cancel b a h

theorem sub_mul' (a b c : Nat) : (a - b) * c = a * c - b * c := by
  cases Nat.le_total b a with
  | inl h =>
      have e : (a - b) * c + b * c = a * c := by
        rw [← Flex.add_mul', Arith.sub_add_cancel a b h]
      rw [← e, Arith.add_sub_cancel]
  | inr h =>
      rw [Arith.sub_eq_zero_of_le a b h, Nat.zero_mul,
        Arith.sub_eq_zero_of_le _ _ (Nat.mul_le_mul_right c h)]

theorem sub_le_sub_left' {a b : Nat} (c : Nat) (h : a ≤ b) : c - b ≤ c - a := by
  cases Nat.le_total b c with
  | inl hbc =>
      apply Arith.le_of_add_le_add_right b
      rw [Arith.sub_add_cancel c b hbc]
      have e : c - a + b = c - a + a + (b - a) := by
        rw [Nat.add_assoc, add_sub_of_le' h]
      rw [e, Arith.sub_add_cancel c a (Nat.le_trans h hbc)]
      exact Nat.le_add_right c _
  | inr hcb => rw [Arith.sub_eq_zero_of_le c b hcb]; exact Nat.zero_le _

/-- The larger of two numbers. -/
def maxN (a b : Nat) : Nat := if a ≤ b then b else a

theorem le_maxN_left (a b : Nat) : a ≤ maxN a b := by
  unfold maxN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact h
  · rw [if_neg h]; exact Nat.le_refl a

theorem le_maxN_right (a b : Nat) : b ≤ maxN a b := by
  unfold maxN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact Nat.le_refl b
  · rw [if_neg h]; exact Nat.le_of_lt (Nat.lt_of_not_le h)

theorem maxN_le {a b c : Nat} (ha : a ≤ c) (hb : b ≤ c) : maxN a b ≤ c := by
  unfold maxN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact hb
  · rw [if_neg h]; exact ha

theorem maxN_of_le {a b : Nat} (h : a ≤ b) : maxN a b = b := by
  unfold maxN; rw [if_pos h]

theorem maxN_of_ge {a b : Nat} (h : b ≤ a) : maxN a b = a := by
  unfold maxN
  by_cases hab : a ≤ b
  · rw [if_pos hab]; exact Nat.le_antisymm h hab
  · rw [if_neg hab]

/-! ### Lengths (CSS Grid 7.2.1; CSS Box Alignment 8.1 and 8.3) -/

/-- Percentages are carried in millionths of their basis: `pctOne` is `100%`. -/
def pctOne : Nat := 1000000

/-- A `<length-percentage>` resolved against `basis`: a length (`pct` false) is itself, in
    units; a percentage of a definite basis is that part of it, rounded down to a unit; a
    percentage of an indefinite basis is unresolved (`false`). -/
def lenFields (pct : Bool) (v : Nat) (definite : Bool) (basis : Nat) : Bool × Nat :=
  if pct then (if definite then (true, basis * v / pctOne) else (false, 0)) else (true, v)

/-- A gutter (`column-gap`, `row-gap`): a percentage of an indefinite basis resolves to zero
    (CSS Box Alignment 8.3). -/
def gapOf (pct : Bool) (v : Nat) (definite : Bool) (basis : Nat) : Nat :=
  (lenFields pct v definite basis).2

theorem len_px (v : Nat) (d : Bool) (basis : Nat) : lenFields false v d basis = (true, v) := rfl

theorem len_pct_indefinite (v basis : Nat) : lenFields true v false basis = (false, 0) := rfl

theorem len_pct_definite (v basis : Nat) :
    lenFields true v true basis = (true, basis * v / pctOne) := rfl

theorem len_pct_le_basis {v : Nat} (basis : Nat) (h : v ≤ pctOne) :
    (lenFields true v true basis).2 ≤ basis := by
  show basis * v / pctOne ≤ basis
  apply Flex.div_le_of_lt_mul (by decide)
  rw [Flex.add_mul', Nat.one_mul]
  exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_left basis h)
    (Nat.lt_add_of_pos_right (by decide))

theorem len_pct_full (basis : Nat) : (lenFields true pctOne true basis).2 = basis := by
  show basis * pctOne / pctOne = basis
  apply Flex.div_unique (by decide) (Nat.le_refl _)
  rw [Flex.add_mul', Nat.one_mul]
  exact Nat.lt_add_of_pos_right (by decide)

theorem len_pct_mono {v w : Nat} (basis : Nat) (h : v ≤ w) :
    (lenFields true v true basis).2 ≤ (lenFields true w true basis).2 :=
  Flex.div_mono pctOne (by decide) (Nat.mul_le_mul_left basis h)

theorem gap_pct_indefinite (v basis : Nat) : gapOf true v false basis = 0 := rfl

theorem gap_px (v : Nat) (d : Bool) (basis : Nat) : gapOf false v d basis = v := rfl


/-! ### Track sizing functions (CSS Grid 7.2) -/

/-- One end of a track sizing function, percentages already resolved (`lenFields`; a
    percentage of an indefinite size is `auto`, 7.2.1): a fixed length in units, `auto`,
    `min-content`, `max-content`, or a flexible length in millionths of `1fr`. -/
inductive Breadth where
  | fixed (u : Nat)
  | auto
  | minContent
  | maxContent
  | flex (f : Nat)

/-- A track sizing function `minmax(min, max)`. -/
structure TrackFn where
  min : Breadth
  max : Breadth

/-- A single breadth used as a track sizing function: itself at both ends, except that a
    flexible length is `minmax(auto, <flex>)` (7.2.4). -/
def TrackFn.single : Breadth → TrackFn
  | .fixed u => ⟨.fixed u, .fixed u⟩
  | .auto => ⟨.auto, .auto⟩
  | .minContent => ⟨.minContent, .minContent⟩
  | .maxContent => ⟨.maxContent, .maxContent⟩
  | .flex f => ⟨.auto, .flex f⟩

/-- The code a kernel receives for a breadth: kind `0` fixed, `1` auto, `2` min-content,
    `3` max-content, `4` flexible, with its value (units or millionths of `1fr`). Unknown
    kinds read as `auto`. -/
def Breadth.ofCode (k v : Nat) : Breadth :=
  if k = 0 then .fixed v else if k = 2 then .minContent else if k = 3 then .maxContent
  else if k = 4 then .flex v else .auto

def Breadth.kind : Breadth → Nat
  | .fixed _ => 0
  | .auto => 1
  | .minContent => 2
  | .maxContent => 3
  | .flex _ => 4

def Breadth.value : Breadth → Nat
  | .fixed u => u
  | .auto => 0
  | .minContent => 0
  | .maxContent => 0
  | .flex f => f

theorem Breadth.ofCode_code : ∀ b : Breadth, Breadth.ofCode b.kind b.value = b
  | .fixed _ => rfl
  | .auto => rfl
  | .minContent => rfl
  | .maxContent => rfl
  | .flex _ => rfl

/-- The flex factor of a track: its `fr` value when the max track sizing function is
    flexible, zero otherwise. -/
def TrackFn.factor (fn : TrackFn) : Nat :=
  match fn.max with
  | .fixed _ => 0
  | .auto => 0
  | .minContent => 0
  | .maxContent => 0
  | .flex f => f

/-- Whether the max track sizing function is flexible (a flexible track, 12.7). -/
def TrackFn.flexible (fn : TrackFn) : Bool :=
  match fn.max with
  | .fixed _ => false
  | .auto => false
  | .minContent => false
  | .maxContent => false
  | .flex _ => true

/-! ### Initial sizes (CSS Grid 12.4) -/

/-- A track's base size and growth limit; `none` is an infinite growth limit. -/
structure Sizes where
  base : Nat
  limit : Option Nat

/-- 12.4: a fixed min track sizing function gives its length as the initial base size;
    an intrinsic or flexible one gives zero. -/
def baseInit : Breadth → Nat
  | .fixed u => u
  | .auto => 0
  | .minContent => 0
  | .maxContent => 0
  | .flex _ => 0

/-- 12.4: a fixed max track sizing function gives its length as the initial growth limit,
    raised to the base size if below it; an intrinsic or flexible one gives infinity. -/
def limitInit (fn : TrackFn) : Option Nat :=
  match fn.max with
  | .fixed u => some (maxN (baseInit fn.min) u)
  | .auto => none
  | .minContent => none
  | .maxContent => none
  | .flex _ => none

def init (fn : TrackFn) : Sizes := ⟨baseInit fn.min, limitInit fn⟩

/-- A growth limit is never below the base size (12.4, 12.5 step 2). -/
def Sizes.ok (s : Sizes) : Prop := ∀ l, s.limit = some l → s.base ≤ l

theorem init_ok (fn : TrackFn) : (init fn).ok := by
  intro l hl
  show baseInit fn.min ≤ l
  have hl' : limitInit fn = some l := hl
  unfold limitInit at hl'
  cases hmax : fn.max with
  | fixed u =>
      rw [hmax] at hl'
      cases hl'
      exact le_maxN_left _ _
  | auto => rw [hmax] at hl'; cases hl'
  | minContent => rw [hmax] at hl'; cases hl'
  | maxContent => rw [hmax] at hl'; cases hl'
  | flex _ => rw [hmax] at hl'; cases hl'

theorem init_fixed (u v : Nat) : init ⟨.fixed u, .fixed v⟩ = ⟨u, some (maxN u v)⟩ := rfl

theorem init_flex (f : Nat) : init (TrackFn.single (.flex f)) = ⟨0, none⟩ := rfl

/-! ### Items in one track (CSS Grid 12.5 steps 2, 4 and 5) -/

/-- An item's contributions in one axis (CSS Grid 6.6, CSS Sizing 3 5.2): its minimum
    contribution (used by `auto` minimums), its min-content contribution and its max-content
    contribution, in units. -/
structure Contrib where
  minimum : Nat
  minC : Nat
  maxC : Nat

/-- A growth limit raised to a contribution; an infinite limit takes the contribution. -/
def raiseLimit (l : Option Nat) (c : Nat) : Option Nat :=
  match l with
  | none => some c
  | some x => some (maxN x c)

/-- The base size after an item that spans only this track (12.5 step 2; step 4 for a
    flexible track, whose min is `auto`): a min-content minimum takes the min-content
    contribution, a max-content minimum the max-content contribution, an `auto` minimum the
    minimum contribution; a fixed minimum is unchanged. -/
def baseAfter (fn : TrackFn) (base : Nat) (c : Contrib) : Nat :=
  match fn.min with
  | .fixed _ => base
  | .auto => maxN base c.minimum
  | .minContent => maxN base c.minC
  | .maxContent => maxN base c.maxC
  | .flex _ => maxN base c.minimum

/-- The growth limit after such an item (12.5 step 2): a min-content maximum takes the
    min-content contribution, an `auto` or max-content maximum the max-content contribution;
    fixed and flexible maximums are unchanged. -/
def limitAfter (fn : TrackFn) (l : Option Nat) (c : Contrib) : Option Nat :=
  match fn.max with
  | .fixed _ => l
  | .flex _ => l
  | .minContent => raiseLimit l c.minC
  | .auto => raiseLimit l c.maxC
  | .maxContent => raiseLimit l c.maxC

/-- One item in one track: the new base size, and the new growth limit raised to it if below
    ("If a track's growth limit is now less than its base size, increase the growth limit to
    match the base size"). -/
def contribute (fn : TrackFn) (s : Sizes) (c : Contrib) : Sizes :=
  let b := baseAfter fn s.base c
  ⟨b, match limitAfter fn s.limit c with
    | none => none
    | some x => some (maxN b x)⟩

/-- 12.5 step 5: an infinite growth limit becomes the base size. -/
def finishLimit (s : Sizes) : Nat :=
  match s.limit with
  | none => s.base
  | some l => l

theorem baseAfter_ge (fn : TrackFn) (base : Nat) (c : Contrib) : base ≤ baseAfter fn base c := by
  unfold baseAfter
  cases fn.min with
  | fixed _ => exact Nat.le_refl _
  | auto => exact le_maxN_left _ _
  | minContent => exact le_maxN_left _ _
  | maxContent => exact le_maxN_left _ _
  | flex _ => exact le_maxN_left _ _

theorem contribute_ok (fn : TrackFn) (s : Sizes) (c : Contrib) : (contribute fn s c).ok := by
  intro l hl
  show baseAfter fn s.base c ≤ l
  have hl' : (match limitAfter fn s.limit c with
    | none => none
    | some x => some (maxN (baseAfter fn s.base c) x)) = some l := hl
  cases h : limitAfter fn s.limit c with
  | none => rw [h] at hl'; cases hl'
  | some x => rw [h] at hl'; cases hl'; exact le_maxN_left _ _

/-- Items never shrink a track. -/
theorem contribute_base_ge (fn : TrackFn) (s : Sizes) (c : Contrib) :
    s.base ≤ (contribute fn s c).base :=
  baseAfter_ge fn s.base c

/-- A fixed minimum is never changed by items. -/
theorem contribute_fixed_min {fn : TrackFn} {u : Nat} (h : fn.min = .fixed u) (s : Sizes)
    (c : Contrib) : (contribute fn s c).base = s.base := by
  show baseAfter fn s.base c = s.base
  unfold baseAfter; rw [h]

/-- A track with fixed min and max sizing functions is never changed by items. -/
theorem contribute_fixed {fn : TrackFn} {u v : Nat} (hmin : fn.min = .fixed u)
    (hmax : fn.max = .fixed v) {s : Sizes} (hs : s.ok) (c : Contrib) :
    contribute fn s c = s := by
  have hb : baseAfter fn s.base c = s.base := by unfold baseAfter; rw [hmin]
  have hl : limitAfter fn s.limit c = s.limit := by unfold limitAfter; rw [hmax]
  cases s with
  | mk base limit =>
      show (⟨baseAfter fn base c, match limitAfter fn limit c with
        | none => none
        | some x => some (maxN (baseAfter fn base c) x)⟩ : Sizes) = ⟨base, limit⟩
      have hb' : baseAfter fn base c = base := hb
      have hl' : limitAfter fn limit c = limit := hl
      rw [hb', hl']
      cases limit with
      | none => rfl
      | some x =>
          have hx : base ≤ x := hs x rfl
          show (⟨base, some (maxN base x)⟩ : Sizes) = ⟨base, some x⟩
          rw [maxN_of_le hx]

/-- An `auto` minimum covers the minimum contribution of every item in the track. -/
theorem contribute_auto_covers {fn : TrackFn} (h : fn.min = .auto) (s : Sizes) (c : Contrib) :
    c.minimum ≤ (contribute fn s c).base := by
  show c.minimum ≤ baseAfter fn s.base c
  unfold baseAfter; rw [h]; exact le_maxN_right _ _

/-- An `auto` or max-content maximum covers the max-content contribution. -/
theorem contribute_max_covers {fn : TrackFn} (h : fn.max = .auto ∨ fn.max = .maxContent)
    (s : Sizes) (c : Contrib) : ∃ l, (contribute fn s c).limit = some l ∧ c.maxC ≤ l := by
  have hl : ∃ x, limitAfter fn s.limit c = some x ∧ c.maxC ≤ x := by
    unfold limitAfter
    cases h with
    | inl ha =>
        rw [ha]
        cases s.limit with
        | none => exact ⟨c.maxC, rfl, Nat.le_refl _⟩
        | some y => exact ⟨maxN y c.maxC, rfl, le_maxN_right _ _⟩
    | inr hm =>
        rw [hm]
        cases s.limit with
        | none => exact ⟨c.maxC, rfl, Nat.le_refl _⟩
        | some y => exact ⟨maxN y c.maxC, rfl, le_maxN_right _ _⟩
  match hl with
  | ⟨x, hx, hc⟩ =>
      refine ⟨maxN (baseAfter fn s.base c) x, ?_, Nat.le_trans hc (le_maxN_right _ _)⟩
      show (match limitAfter fn s.limit c with
        | none => none
        | some x => some (maxN (baseAfter fn s.base c) x)) = _
      rw [hx]

theorem finishLimit_ge {s : Sizes} (hs : s.ok) : s.base ≤ finishLimit s := by
  unfold finishLimit
  cases h : s.limit with
  | none => exact Nat.le_refl _
  | some l => exact hs l h

/-- The kernels' fields of a track's sizes: base size, whether the growth limit is finite,
    and the growth limit (zero when infinite). -/
def Sizes.fields (s : Sizes) : Nat × Bool × Nat :=
  match s.limit with
  | none => (s.base, false, 0)
  | some l => (s.base, true, l)

/-- The sizes a kernel's fields stand for. -/
def Sizes.ofFields (base : Nat) (has : Bool) (l : Nat) : Sizes :=
  ⟨base, if has then some l else none⟩

theorem Sizes.ofFields_fields (s : Sizes) :
    Sizes.ofFields s.fields.1 s.fields.2.1 s.fields.2.2 = s := by
  cases s with
  | mk base limit =>
      cases limit with
      | none => rfl
      | some l => rfl

/-- `grid_track_init`: the initial sizes of a track from its two breadths' codes. -/
def initFields (minK minV maxK maxV : Nat) : Nat × Bool × Nat :=
  (init ⟨Breadth.ofCode minK minV, Breadth.ofCode maxK maxV⟩).fields

/-- `grid_track_contribute`: one item's contributions applied to a track's sizes. -/
def contributeFields (minK maxK base : Nat) (has : Bool) (l minimum minC maxC : Nat) :
    Nat × Bool × Nat :=
  (contribute ⟨Breadth.ofCode minK 0, Breadth.ofCode maxK 0⟩ (Sizes.ofFields base has l)
    ⟨minimum, minC, maxC⟩).fields

/-- `grid_track_limit`: the growth limit after 12.5 step 5. -/
def limitFields (base : Nat) (has : Bool) (l : Nat) : Nat :=
  finishLimit (Sizes.ofFields base has l)

theorem contribute_value_irrelevant (fn : TrackFn) (s : Sizes) (c : Contrib) :
    contribute ⟨Breadth.ofCode fn.min.kind 0, Breadth.ofCode fn.max.kind 0⟩ s c =
      contribute fn s c := by
  cases fn with
  | mk mn mx =>
      cases mn <;> cases mx <;> rfl


/-! ### Lists, pointwise (no `propext`) -/

/-- Two lists of the same length related position by position. -/
inductive Pw {α β : Type} (R : α → β → Prop) : List α → List β → Prop
  | nil : Pw R [] []
  | cons {a : α} {b : β} {l : List α} {m : List β} : R a b → Pw R l m → Pw R (a :: l) (b :: m)

theorem Pw.of_map {α β : Type} (f : α → β) : ∀ l : List α, Pw (fun a b => b = f a) l (l.map f)
  | [] => Pw.nil
  | _ :: r => Pw.cons rfl (Pw.of_map f r)

theorem Pw.comp {α β γ : Type} {R : α → β → Prop} {S : β → γ → Prop} {U : α → γ → Prop}
    (h : ∀ a b c, R a b → S b c → U a c) :
    ∀ {l : List α} {m : List β} {n : List γ}, Pw R l m → Pw S m n → Pw U l n
  | _, _, _, Pw.nil, Pw.nil => Pw.nil
  | _, _, _, Pw.cons hab hr, Pw.cons hbc hs => Pw.cons (h _ _ _ hab hbc) (Pw.comp h hr hs)

theorem Pw.imp {α β : Type} {R S : α → β → Prop} (h : ∀ a b, R a b → S a b) :
    ∀ {l : List α} {m : List β}, Pw R l m → Pw S l m
  | _, _, Pw.nil => Pw.nil
  | _, _, Pw.cons hab hr => Pw.cons (h _ _ hab) (Pw.imp h hr)

theorem Pw.self {α : Type} {R : α → α → Prop} (h : ∀ a, R a a) : ∀ l : List α, Pw R l l
  | [] => Pw.nil
  | a :: r => Pw.cons (h a) (Pw.self h r)

theorem map_map' {α β γ : Type} (f : α → β) (g : β → γ) :
    ∀ l : List α, (l.map f).map g = l.map (fun a => g (f a))
  | [] => rfl
  | a :: r => by
      show g (f a) :: (r.map f).map g = g (f a) :: r.map (fun a => g (f a))
      rw [map_map' f g r]

theorem length_map' {α β : Type} (f : α → β) : ∀ l : List α, (l.map f).length = l.length
  | [] => rfl
  | _ :: r => by
      show (r.map f).length + 1 = r.length + 1
      rw [length_map' f r]

theorem sumBy_mul_left {α : Type} (k : Nat) (g : α → Nat) :
    ∀ l : List α, Flex.sumBy (fun a => k * g a) l = k * Flex.sumBy g l
  | [] => (Nat.mul_zero k).symm
  | a :: r => by
      show k * g a + Flex.sumBy (fun a => k * g a) r = k * (g a + Flex.sumBy g r)
      rw [sumBy_mul_left k g r, Nat.mul_add]

theorem sumBy_mul_right {α : Type} (k : Nat) (g : α → Nat) :
    ∀ l : List α, Flex.sumBy (fun a => g a * k) l = Flex.sumBy g l * k
  | [] => (Nat.zero_mul k).symm
  | a :: r => by
      show g a * k + Flex.sumBy (fun a => g a * k) r = (g a + Flex.sumBy g r) * k
      rw [sumBy_mul_right k g r, Flex.add_mul']

/-! ### Expanding flexible tracks (CSS Grid 12.7 and 12.7.1) -/

/-- A track entering 12.7: its base size after 12.5 and 12.6, its flex factor (millionths of
    `1fr`), and whether it is a flexible track. -/
structure FrTrack where
  base : Nat
  flex : Nat
  flexible : Bool

/-- A track during "find the size of an fr" (12.7.1): `frozen` is "treated as inflexible". -/
structure FrSlot where
  base : Nat
  flex : Nat
  flexible : Bool
  frozen : Bool

namespace FrSlot

/-- The base size an inflexible track takes from the space to fill (12.7.1 step 1). -/
def fixedPart (s : FrSlot) : Nat := if s.frozen then s.base else 0

/-- The flex factor a flexible track adds to the flex factor sum (12.7.1 step 2). -/
def flexPart (s : FrSlot) : Nat := if s.frozen then 0 else s.flex

/-- The base size of a track still treated as flexible. -/
def openBase (s : FrSlot) : Nat := if s.frozen then 0 else s.base

def openCount (s : FrSlot) : Nat := if s.frozen then 0 else 1

def freeze (s : FrSlot) : FrSlot := ⟨s.base, s.flex, s.flexible, true⟩

end FrSlot

/-- Non-flexible tracks are inflexible from the start. -/
def FrTrack.slot (t : FrTrack) : FrSlot := ⟨t.base, t.flex, t.flexible, !t.flexible⟩

/-- 12.7.1 step 2: the flex factor sum, raised to one (`1fr`) when below it. -/
def frTotal (F : Nat) : Nat := if F < Flex.factorOne then Flex.factorOne else F

/-- 12.7.1 step 1: the space to fill less the gutters (`fixed`, each gutter being a fixed
    track, 11.1) and the base sizes of the inflexible tracks, floored at zero. -/
def leftover (space fixed : Nat) (ss : List FrSlot) : Nat :=
  space - (fixed + Flex.sumBy FrSlot.fixedPart ss)

/-- The divisor of the hypothetical fr size: the hypothetical fr size is `leftover / T` units
    per millionth of `1fr`, so a track with factor `w` would take `leftover * w / T`. -/
def frT (ss : List FrSlot) : Nat := frTotal (Flex.sumBy FrSlot.flexPart ss)

/-- 12.7.1 step 4: a flexible track whose share at the hypothetical fr size,
    `L * flex / T`, is less than its base size. -/
def violates (L T : Nat) (s : FrSlot) : Bool := !s.frozen && decide (L * s.flex < s.base * T)

def violCount (L T : Nat) (s : FrSlot) : Nat := if violates L T s = true then 1 else 0

def freezeIf (L T : Nat) (s : FrSlot) : FrSlot := if violates L T s = true then s.freeze else s

/-- 12.7.1 step 4: every violating track is treated as inflexible. -/
def frRound (space fixed : Nat) (ss : List FrSlot) : List FrSlot :=
  ss.map (freezeIf (leftover space fixed ss) (frT ss))

/-- 12.7.1 with `fuel` restarts: it stops when no track violates, which `fuel` = the number of
    tracks guarantees (`frSolve_stable`). -/
def frFind (space fixed : Nat) : Nat → List FrSlot → List FrSlot
  | 0, ss => ss
  | f + 1, ss =>
      if Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss = 0 then ss
      else frFind space fixed f (frRound space fixed ss)

/-- The tracks after 12.7.1 for a space to fill. -/
def frSolve (space fixed : Nat) (ts : List FrTrack) : List FrSlot :=
  frFind space fixed ts.length (ts.map FrTrack.slot)

/-- The used flex fraction as the pair `(L, T)`: `L / T` units per millionth of `1fr`. -/
def frUsed (space fixed : Nat) (ts : List FrTrack) : Nat × Nat :=
  (leftover space fixed (frSolve space fixed ts), frT (frSolve space fixed ts))

/-- 12.7: an inflexible track keeps its base size; a flexible one takes the larger of its base
    size and its share of the leftover space. Shares are cumulative-rounded over the flex
    factors in track order (`Flex.shareOf`, halves up), so they add up to the distributed
    space exactly. -/
def frShares (L T : Nat) : Nat → List FrSlot → List Nat
  | _, [] => []
  | P, s :: r =>
      (if s.frozen then s.base else maxN s.base (Flex.shareOf L P s.flex T)) ::
        frShares L T (P + s.flexPart) r

/-- 12.7 with a definite free space: the used sizes of the tracks, in order. When the free
    space (the space less the gutters and every base size) is zero, the used flex fraction is
    zero and every track keeps its base size. -/
def expandFlex (space fixed : Nat) (ts : List FrTrack) : List Nat :=
  if space ≤ fixed + Flex.sumBy FrTrack.base ts then ts.map FrTrack.base
  else frShares (frUsed space fixed ts).1 (frUsed space fixed ts).2 0 (frSolve space fixed ts)

/-! #### Bookkeeping -/

theorem frTotal_pos (F : Nat) : 0 < frTotal F := by
  unfold frTotal
  by_cases h : F < Flex.factorOne
  · rw [if_pos h]; decide
  · rw [if_neg h]; exact Nat.lt_of_lt_of_le (by decide) (Nat.le_of_not_lt h)

theorem frTotal_ge (F : Nat) : F ≤ frTotal F := by
  unfold frTotal
  by_cases h : F < Flex.factorOne
  · rw [if_pos h]; exact Nat.le_of_lt h
  · rw [if_neg h]; exact Nat.le_refl F

theorem frTotal_ge_one (F : Nat) : Flex.factorOne ≤ frTotal F := by
  unfold frTotal
  by_cases h : F < Flex.factorOne
  · rw [if_pos h]; exact Nat.le_refl _
  · rw [if_neg h]; exact Nat.le_of_not_lt h

theorem frTotal_of_ge {F : Nat} (h : Flex.factorOne ≤ F) : frTotal F = F := by
  unfold frTotal; rw [if_neg (Nat.not_lt_of_le h)]

theorem frT_pos (ss : List FrSlot) : 0 < frT ss := frTotal_pos _

theorem violates_true {L T : Nat} {s : FrSlot} (h : violates L T s = true) :
    s.frozen = false ∧ L * s.flex < s.base * T := by
  unfold violates at h
  cases hf : s.frozen with
  | true => rw [hf] at h; exact Bool.noConfusion h
  | false =>
      rw [hf] at h
      exact ⟨rfl, of_decide_eq_true h⟩

theorem violates_false {L T : Nat} {s : FrSlot} (h : violates L T s = false)
    (hf : s.frozen = false) : s.base * T ≤ L * s.flex := by
  unfold violates at h
  rw [hf] at h
  exact Nat.le_of_not_lt (fun hlt => by
    rw [show (!false && decide (L * s.flex < s.base * T)) = true from by
      rw [decide_eq_true hlt]; rfl] at h
    exact Bool.noConfusion h)

theorem violates_frozen {L T : Nat} {s : FrSlot} (hf : s.frozen = true) : violates L T s = false := by
  unfold violates; rw [hf]; rfl

theorem freezeIf_base (L T : Nat) (s : FrSlot) : (freezeIf L T s).base = s.base := by
  unfold freezeIf
  cases violates L T s with
  | true => rfl
  | false => rfl

theorem freezeIf_flex (L T : Nat) (s : FrSlot) : (freezeIf L T s).flex = s.flex := by
  unfold freezeIf
  cases violates L T s with
  | true => rfl
  | false => rfl

theorem freezeIf_flexible (L T : Nat) (s : FrSlot) :
    (freezeIf L T s).flexible = s.flexible := by
  unfold freezeIf
  cases violates L T s with
  | true => rfl
  | false => rfl

theorem freezeIf_frozen_of {L T : Nat} {s : FrSlot} (h : s.frozen = true) :
    (freezeIf L T s).frozen = true := by
  unfold freezeIf
  cases violates L T s with
  | true => rfl
  | false => exact h

theorem freezeIf_keep {L T : Nat} {s : FrSlot} (h : violates L T s = false) : freezeIf L T s = s := by
  unfold freezeIf; rw [h]; rfl

theorem freezeIf_fixedPart (L T : Nat) (s : FrSlot) :
    (freezeIf L T s).fixedPart = s.fixedPart + (if violates L T s = true then s.base else 0) := by
  unfold freezeIf
  cases hv : violates L T s with
  | true =>
      have hf := (violates_true hv).1
      show (if true then s.base else 0) = (if s.frozen then s.base else 0) + (if true = true then s.base else 0)
      rw [hf]; exact (Nat.zero_add _).symm
  | false => show s.fixedPart = s.fixedPart + (if false = true then s.base else 0); rfl

theorem freezeIf_flexPart (L T : Nat) (s : FrSlot) :
    (freezeIf L T s).flexPart + (if violates L T s = true then s.flex else 0) = s.flexPart := by
  unfold freezeIf
  cases hv : violates L T s with
  | true =>
      have hf := (violates_true hv).1
      show (if true then 0 else s.flex) + (if true = true then s.flex else 0) =
        (if s.frozen then 0 else s.flex)
      rw [hf]; exact Nat.zero_add _
  | false => show s.flexPart + (if false = true then s.flex else 0) = s.flexPart; rfl

theorem freezeIf_openCount (L T : Nat) (s : FrSlot) :
    (freezeIf L T s).openCount + violCount L T s = s.openCount := by
  unfold freezeIf violCount
  cases hv : violates L T s with
  | true =>
      have hf := (violates_true hv).1
      show (if true then 0 else 1) + (if true = true then 1 else 0) = (if s.frozen then 0 else 1)
      rw [hf]; rfl
  | false => show s.openCount + (if false = true then 1 else 0) = s.openCount; rfl

theorem freezeIf_openBase (L T : Nat) (s : FrSlot) :
    (freezeIf L T s).fixedPart + (freezeIf L T s).openBase = s.fixedPart + s.openBase := by
  unfold freezeIf
  cases hv : violates L T s with
  | true =>
      have hf := (violates_true hv).1
      show (if true then s.base else 0) + (if true then 0 else s.base) =
        (if s.frozen then s.base else 0) + (if s.frozen then 0 else s.base)
      rw [hf]; exact (Nat.add_zero _).trans (Nat.zero_add _).symm
  | false => rfl

theorem fixed_open_base (s : FrSlot) : s.fixedPart + s.openBase = s.base := by
  unfold FrSlot.fixedPart FrSlot.openBase
  cases s.frozen with
  | true => exact Nat.add_zero _
  | false => exact Nat.zero_add _

theorem violCount_le_open (L T : Nat) (s : FrSlot) : violCount L T s ≤ s.openCount := by
  have h := freezeIf_openCount L T s
  rw [← h]; exact Nat.le_add_left _ _

theorem mem_frRound {space fixed : Nat} {ss : List FrSlot} {s' : FrSlot}
    (h : s' ∈ frRound space fixed ss) :
    ∃ s, s ∈ ss ∧ s' = freezeIf (leftover space fixed ss) (frT ss) s :=
  match Flex.exists_of_mem_map _ h with
  | ⟨s, hs, he⟩ => ⟨s, hs, he.symm⟩

/-- Properties kept by every restart of 12.7.1 hold of its result. -/
theorem frFind_induct (space fixed : Nat) (P : List FrSlot → Prop)
    (step : ∀ ss, P ss → P (frRound space fixed ss)) :
    ∀ (f : Nat) (ss : List FrSlot), P ss → P (frFind space fixed f ss)
  | 0, _, h => h
  | f + 1, ss, h => by
      show P (if Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss = 0 then ss
        else frFind space fixed f (frRound space fixed ss))
      by_cases hz : Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss = 0
      · rw [if_pos hz]; exact h
      · rw [if_neg hz]; exact frFind_induct space fixed P step f _ (step ss h)

/-- The tracks' sizes and factors never change while searching. -/
theorem frRound_fields (space fixed : Nat) (ss : List FrSlot) :
    (frRound space fixed ss).map (fun s => (s.base, s.flex, s.flexible)) =
      ss.map (fun s => (s.base, s.flex, s.flexible)) := by
  unfold frRound
  generalize leftover space fixed ss = L
  generalize frT ss = T
  induction ss with
  | nil => rfl
  | cons s r ih =>
      show ((freezeIf L T s).base, (freezeIf L T s).flex, (freezeIf L T s).flexible) ::
          (r.map (freezeIf L T)).map (fun s => (s.base, s.flex, s.flexible)) =
        (s.base, s.flex, s.flexible) :: r.map (fun s => (s.base, s.flex, s.flexible))
      rw [freezeIf_base, freezeIf_flex, freezeIf_flexible, ih]

theorem frSolve_fields (space fixed : Nat) (ts : List FrTrack) :
    (frSolve space fixed ts).map (fun s => (s.base, s.flex, s.flexible)) =
      ts.map (fun t => (t.base, t.flex, t.flexible)) := by
  have h := frFind_induct space fixed
    (fun ss => ss.map (fun s => (s.base, s.flex, s.flexible)) =
      ts.map (fun t => (t.base, t.flex, t.flexible)))
    (fun ss hss => by show _ = _; rw [frRound_fields]; exact hss) ts.length
    (ts.map FrTrack.slot) (by
      show (ts.map FrTrack.slot).map _ = _
      rw [map_map']
      rfl)
  exact h


/-! #### Restarts only lower the hypothetical fr size -/

/-- `Σ` of a slot function over a round, slot by slot. -/
theorem sumBy_frRound (space fixed : Nat) (g : FrSlot → Nat) (ss : List FrSlot) :
    Flex.sumBy g (frRound space fixed ss) =
      Flex.sumBy (fun s => g (freezeIf (leftover space fixed ss) (frT ss) s)) ss :=
  Flex.sumBy_map _ _ _

/-- The base sizes of the tracks a round freezes. -/
def vBase (L T : Nat) (s : FrSlot) : Nat := if violates L T s = true then s.base else 0

/-- The flex factors of the tracks a round freezes. -/
def vFlex (L T : Nat) (s : FrSlot) : Nat := if violates L T s = true then s.flex else 0

theorem round_fixed (space fixed : Nat) (ss : List FrSlot) :
    Flex.sumBy FrSlot.fixedPart (frRound space fixed ss) =
      Flex.sumBy FrSlot.fixedPart ss + Flex.sumBy (vBase (leftover space fixed ss) (frT ss)) ss := by
  rw [sumBy_frRound, ← Flex.sumBy_add]
  exact Flex.sumBy_eq_mem (fun s _ => freezeIf_fixedPart _ _ s)

theorem round_flex (space fixed : Nat) (ss : List FrSlot) :
    Flex.sumBy FrSlot.flexPart (frRound space fixed ss) +
      Flex.sumBy (vFlex (leftover space fixed ss) (frT ss)) ss = Flex.sumBy FrSlot.flexPart ss := by
  rw [sumBy_frRound, ← Flex.sumBy_add]
  exact Flex.sumBy_eq_mem (fun s _ => freezeIf_flexPart _ _ s)

theorem round_open (space fixed : Nat) (ss : List FrSlot) :
    Flex.sumBy FrSlot.openCount (frRound space fixed ss) +
      Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss =
        Flex.sumBy FrSlot.openCount ss := by
  rw [sumBy_frRound, ← Flex.sumBy_add]
  exact Flex.sumBy_eq_mem (fun s _ => freezeIf_openCount _ _ s)

theorem round_base (space fixed : Nat) (ss : List FrSlot) :
    Flex.sumBy FrSlot.base (frRound space fixed ss) = Flex.sumBy FrSlot.base ss := by
  rw [sumBy_frRound]
  exact Flex.sumBy_eq_mem (fun s _ => freezeIf_base _ _ s)

/-- Summed over the frozen tracks, step 4's condition: `L * Σw ≤ (Σbase) * T`. -/
theorem violators_sum (L T : Nat) (ss : List FrSlot) :
    L * Flex.sumBy (vFlex L T) ss ≤ Flex.sumBy (vBase L T) ss * T := by
  rw [← sumBy_mul_left, ← sumBy_mul_right]
  apply Flex.sumBy_le_mem
  intro s _
  unfold vFlex vBase
  cases hv : violates L T s with
  | true =>
      show L * s.flex ≤ s.base * T
      exact Nat.le_of_lt (violates_true hv).2
  | false => show L * 0 ≤ 0 * T; rw [Nat.mul_zero]; exact Nat.zero_le _

/-- A restart never raises the hypothetical fr size: `L' / T' ≤ L / T`. -/
theorem round_ratio (space fixed : Nat) (ss : List FrSlot) :
    leftover space fixed (frRound space fixed ss) * frT ss ≤
      leftover space fixed ss * frT (frRound space fixed ss) := by
  have hL : leftover space fixed (frRound space fixed ss) =
      leftover space fixed ss - Flex.sumBy (vBase (leftover space fixed ss) (frT ss)) ss := by
    show space - (fixed + Flex.sumBy FrSlot.fixedPart (frRound space fixed ss)) =
      space - (fixed + Flex.sumBy FrSlot.fixedPart ss) - _
    rw [round_fixed, sub_sub', Nat.add_assoc]
  have hT' : frT ss - Flex.sumBy (vFlex (leftover space fixed ss) (frT ss)) ss ≤
      frT (frRound space fixed ss) := by
    have hF := round_flex space fixed ss
    show frTotal (Flex.sumBy FrSlot.flexPart ss) - _ ≤
      frTotal (Flex.sumBy FrSlot.flexPart (frRound space fixed ss))
    rw [← hF]
    generalize Flex.sumBy FrSlot.flexPart (frRound space fixed ss) = F'
    generalize Flex.sumBy (vFlex (leftover space fixed ss) (frT ss)) ss = Wv
    by_cases hs : F' + Wv < Flex.factorOne
    · have e : frTotal (F' + Wv) = Flex.factorOne := by unfold frTotal; rw [if_pos hs]
      rw [e]
      exact Nat.le_trans (Nat.sub_le _ _) (frTotal_ge_one F')
    · rw [frTotal_of_ge (Nat.le_of_not_lt hs), Arith.add_sub_cancel]
      exact frTotal_ge F'
  have hv := violators_sum (leftover space fixed ss) (frT ss) ss
  rw [hL]
  generalize leftover space fixed ss = L at hT' hv ⊢
  generalize frT ss = T at hT' hv ⊢
  generalize Flex.sumBy (vBase L T) ss = Bv at hv ⊢
  generalize Flex.sumBy (vFlex L T) ss = Wv at hT' hv
  calc (L - Bv) * T = L * T - Bv * T := sub_mul' L Bv T
    _ ≤ L * T - L * Wv := sub_le_sub_left' _ hv
    _ = (T - Wv) * L := by rw [sub_mul', Nat.mul_comm L T, Nat.mul_comm L Wv]
    _ = L * (T - Wv) := Nat.mul_comm _ _
    _ ≤ L * frT (frRound space fixed ss) := Nat.mul_le_mul_left L hT'

/-- A track below the hypothetical share stays below it after a restart. -/
theorem below_transfer {L T L' T' w b : Nat} (hr : L' * T ≤ L * T') (hT' : 0 < T')
    (h : L * w < b * T) : L' * w < b * T' := by
  apply lt_of_mul_lt_mul_right' (c := T)
  calc L' * w * T = L' * T * w := mul_right_comm' _ _ _
    _ ≤ L * T' * w := Nat.mul_le_mul_right w hr
    _ = L * w * T' := mul_right_comm' _ _ _
    _ < b * T * T' := mul_lt_mul_right' hT' h
    _ = b * T' * T := mul_right_comm' _ _ _

/-- What every restart keeps: non-flexible tracks are inflexible, and every flexible track
    treated as inflexible has a share at the current hypothetical fr size below its base size
    (12.7.1 step 4 still holds of it). -/
def FrInv (space fixed : Nat) (ss : List FrSlot) : Prop :=
  ∀ s, s ∈ ss → (s.flexible = false → s.frozen = true) ∧
    (s.flexible = true → s.frozen = true →
      leftover space fixed ss * s.flex < s.base * frT ss)

theorem frInv_round {space fixed : Nat} {ss : List FrSlot} (h : FrInv space fixed ss) :
    FrInv space fixed (frRound space fixed ss) := by
  intro s' hs'
  match mem_frRound hs' with
  | ⟨s, hs, he⟩ =>
      have hr := round_ratio space fixed ss
      have hpos := frT_pos (frRound space fixed ss)
      rw [he]
      refine ⟨fun hfl => freezeIf_frozen_of ((h s hs).1 (by rw [← freezeIf_flexible]; exact hfl)),
        fun hfl hfz => ?_⟩
      rw [freezeIf_flex, freezeIf_base]
      rw [freezeIf_flexible] at hfl
      apply below_transfer hr hpos
      cases hv : violates (leftover space fixed ss) (frT ss) s with
      | true => exact (violates_true hv).2
      | false =>
          rw [freezeIf_keep hv] at hfz
          exact (h s hs).2 hfl hfz

theorem frInv_init (space fixed : Nat) (ts : List FrTrack) :
    FrInv space fixed (ts.map FrTrack.slot) := by
  intro s hs
  match Flex.exists_of_mem_map _ hs with
  | ⟨t, _, he⟩ =>
      rw [← he]
      constructor
      · intro hfl
        show (!t.flexible) = true
        have hfl' : t.flexible = false := hfl
        rw [hfl']; rfl
      · intro hfl hfz
        have hfl' : t.flexible = true := hfl
        have hfz' : (!t.flexible) = true := hfz
        rw [hfl'] at hfz'
        exact Bool.noConfusion hfz'

theorem frSolve_inv (space fixed : Nat) (ts : List FrTrack) :
    FrInv space fixed (frSolve space fixed ts) :=
  frFind_induct space fixed (FrInv space fixed) (fun _ h => frInv_round h) ts.length _
    (frInv_init space fixed ts)

/-! #### The search ends at a fixed point of 12.7.1 step 4 -/

theorem violCount_zero_of_closed (L T : Nat) :
    ∀ ss : List FrSlot, Flex.sumBy FrSlot.openCount ss = 0 → Flex.sumBy (violCount L T) ss = 0 :=
  fun ss h => Nat.eq_zero_of_le_zero (by
    rw [← h]; exact Flex.sumBy_le_mem (fun s _ => violCount_le_open L T s))

theorem frFind_stable (space fixed : Nat) :
    ∀ (f : Nat) (ss : List FrSlot), Flex.sumBy FrSlot.openCount ss ≤ f →
      Flex.sumBy (violCount (leftover space fixed (frFind space fixed f ss))
        (frT (frFind space fixed f ss))) (frFind space fixed f ss) = 0
  | 0, ss, h => violCount_zero_of_closed _ _ ss (Nat.eq_zero_of_le_zero h)
  | f + 1, ss, h => by
      show Flex.sumBy (violCount (leftover space fixed (frFind space fixed (f + 1) ss))
        (frT (frFind space fixed (f + 1) ss))) (frFind space fixed (f + 1) ss) = 0
      have e : frFind space fixed (f + 1) ss =
          if Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss = 0 then ss
          else frFind space fixed f (frRound space fixed ss) := rfl
      by_cases hz : Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss = 0
      · rw [e, if_pos hz]; exact hz
      · rw [e, if_neg hz]
        apply frFind_stable space fixed f
        have ho := round_open space fixed ss
        have hpos : 1 ≤ Flex.sumBy (violCount (leftover space fixed ss) (frT ss)) ss :=
          Nat.pos_of_ne_zero hz
        apply Arith.le_of_add_le_add_right 1
        exact Nat.le_trans (Nat.add_le_add_left hpos _) (by rw [ho]; exact h)

theorem openCount_le_one (s : FrSlot) : s.openCount ≤ 1 := by
  unfold FrSlot.openCount
  cases s.frozen with
  | true => exact Nat.zero_le 1
  | false => exact Nat.le_refl 1

/-- After the search no flexible track violates 12.7.1 step 4. -/
theorem frSolve_stable (space fixed : Nat) (ts : List FrTrack) :
    Flex.sumBy (violCount (frUsed space fixed ts).1 (frUsed space fixed ts).2)
      (frSolve space fixed ts) = 0 := by
  apply frFind_stable
  have h := Flex.sumBy_le_length FrSlot.openCount openCount_le_one (ts.map FrTrack.slot)
  have hl : (ts.map FrTrack.slot).length = ts.length := length_map' FrTrack.slot ts
  rw [hl] at h
  exact h


/-! #### The used sizes -/

theorem le_sub_of_add_le' {a b c : Nat} (h : a + b ≤ c) : b ≤ c - a := by
  have e := Nat.sub_le_sub_right h a
  rw [Nat.add_comm, Arith.add_sub_cancel] at e
  exact e

theorem exists_or_all {α : Type} (p : α → Bool) :
    ∀ l : List α, (∃ a, a ∈ l ∧ p a = true) ∨ (∀ a, a ∈ l → p a = false)
  | [] => Or.inr (fun _ h => nomatch h)
  | a :: r => by
      cases hp : p a with
      | true => exact Or.inl ⟨a, List.Mem.head r, hp⟩
      | false =>
          cases exists_or_all p r with
          | inl he =>
              match he with
              | ⟨b, hb, hpb⟩ => exact Or.inl ⟨b, List.Mem.tail a hb, hpb⟩
          | inr ha =>
              exact Or.inr (fun b hb => by
                cases hb with
                | head _ => exact hp
                | tail _ hm => exact ha b hm)

theorem Pw.of_map_eq {α β γ : Type} (f : α → γ) (g : β → γ) :
    ∀ (l : List α) (m : List β), l.map f = m.map g → Pw (fun a b => f a = g b) l m
  | [], [], _ => Pw.nil
  | [], b :: m, h => by
      have h' : ([] : List γ) = g b :: m.map g := h
      exact nomatch h'
  | a :: l, [], h => by
      have h' : f a :: l.map f = ([] : List γ) := h
      exact nomatch h'
  | a :: l, b :: m, h => by
      have h' : f a :: l.map f = g b :: m.map g := h
      injection h' with h1 h2
      exact Pw.cons h1 (Pw.of_map_eq f g l m h2)

theorem Pw.mem_left {α β : Type} {R : α → β → Prop} :
    ∀ {l : List α} {m : List β}, Pw R l m → Pw (fun a b => a ∈ l ∧ R a b) l m
  | _, _, Pw.nil => Pw.nil
  | _, _, Pw.cons (a := a) (l := l) hab hr =>
      Pw.cons ⟨List.Mem.head l, hab⟩
        (Pw.imp (fun _ _ hxy => ⟨List.Mem.tail a hxy.1, hxy.2⟩) (Pw.mem_left hr))

/-- A share of the leftover space is at least the base size of a track that does not
    violate 12.7.1 step 4. -/
theorem share_ge_base {L T P w b : Nat} (hT : 0 < T) (h : b * T ≤ L * w) :
    b ≤ Flex.shareOf L P w T := by
  have hp := (Flex.share_proportional L P w hT).2
  apply Nat.le_of_lt_succ
  apply lt_of_mul_lt_mul_right' (c := T)
  rw [Nat.succ_mul]
  exact Nat.lt_of_le_of_lt h hp

/-- The used size of each track against its slot after the search. -/
theorem frShares_pw {L T : Nat} (hT : 0 < T) :
    ∀ (P : Nat) (ss : List FrSlot), (∀ s, s ∈ ss → s.frozen = false → s.base * T ≤ L * s.flex) →
      Pw (fun s x => (s.frozen = true → x = s.base) ∧
        (s.frozen = false → x * T < L * s.flex + T ∧ L * s.flex < x * T + T))
        ss (frShares L T P ss)
  | _, [], _ => Pw.nil
  | P, s :: r, h => by
      apply Pw.cons _ (frShares_pw hT (P + s.flexPart) r (fun x hx => h x (List.Mem.tail s hx)))
      constructor
      · intro hf
        show (if s.frozen then s.base else maxN s.base (Flex.shareOf L P s.flex T)) = s.base
        rw [if_pos hf]
      · intro hf
        show (if s.frozen then s.base else maxN s.base (Flex.shareOf L P s.flex T)) * T < _ ∧
          _ < (if s.frozen then s.base else maxN s.base (Flex.shareOf L P s.flex T)) * T + T
        rw [if_neg (Flex.ne_true_of_eq_false hf),
          maxN_of_le (share_ge_base hT (h s (List.Mem.head r) hf))]
        exact Flex.share_proportional L P s.flex hT

theorem frShares_sum {L T : Nat} (hT : 0 < T) :
    ∀ (P : Nat) (ss : List FrSlot), (∀ s, s ∈ ss → s.frozen = false → s.base * T ≤ L * s.flex) →
      Flex.sumBy id (frShares L T P ss) + Flex.pre L P T =
        Flex.sumBy FrSlot.fixedPart ss + Flex.pre L (P + Flex.sumBy FrSlot.flexPart ss) T
  | P, [], _ => by
      show 0 + Flex.pre L P T = 0 + Flex.pre L (P + 0) T
      rw [Nat.add_zero]
  | P, s :: r, h => by
      have ih := frShares_sum hT (P + s.flexPart) r (fun x hx => h x (List.Mem.tail s hx))
      show (if s.frozen then s.base else maxN s.base (Flex.shareOf L P s.flex T)) +
          Flex.sumBy id (frShares L T (P + s.flexPart) r) + Flex.pre L P T =
        (s.fixedPart + Flex.sumBy FrSlot.fixedPart r) +
          Flex.pre L (P + (s.flexPart + Flex.sumBy FrSlot.flexPart r)) T
      cases hf : s.frozen with
      | true =>
          have e1 : s.fixedPart = s.base := by unfold FrSlot.fixedPart; rw [hf]; rfl
          have e2 : s.flexPart = 0 := by unfold FrSlot.flexPart; rw [hf]; rfl
          rw [e2, Nat.add_zero] at ih
          rw [if_pos rfl, e1, e2, Nat.add_zero, Nat.zero_add, Nat.add_assoc, ih, Nat.add_assoc]
      | false =>
          have e1 : s.fixedPart = 0 := by unfold FrSlot.fixedPart; rw [hf]; rfl
          have e2 : s.flexPart = s.flex := by unfold FrSlot.flexPart; rw [hf]; rfl
          rw [e2] at ih
          rw [if_neg (fun h' => Bool.noConfusion h'),
            maxN_of_le (share_ge_base hT (h s (List.Mem.head r) hf)), e1, e2,
            Nat.add_right_comm, Flex.shareOf_add, Nat.add_comm, ih, Nat.zero_add, Nat.add_assoc P]

/-- The result of 12.7.1 (`frSolve`) is a fixed point of its step 4: every track still treated
    as flexible is flexible and takes at least its base size at the hypothetical fr size, and
    every flexible track treated as inflexible would take less. `L` and `T` are steps 1 to 3
    over that result. -/
theorem fr_find_fixed_point (space fixed : Nat) (ts : List FrTrack) :
    (frUsed space fixed ts).1 =
        space - (fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts)) ∧
      (frUsed space fixed ts).2 = frTotal (Flex.sumBy FrSlot.flexPart (frSolve space fixed ts)) ∧
      ∀ s, s ∈ frSolve space fixed ts →
        (s.frozen = false → s.flexible = true ∧
          s.base * (frUsed space fixed ts).2 ≤ (frUsed space fixed ts).1 * s.flex) ∧
        (s.flexible = true → s.frozen = true →
          (frUsed space fixed ts).1 * s.flex < s.base * (frUsed space fixed ts).2) := by
  refine ⟨rfl, rfl, fun s hs => ⟨fun hf => ⟨?_, ?_⟩, (frSolve_inv space fixed ts s hs).2⟩⟩
  · cases hfl : s.flexible with
    | true => rfl
    | false =>
        have := (frSolve_inv space fixed ts s hs).1 hfl
        rw [hf] at this
        exact Bool.noConfusion this
  · have h0 := Flex.eq_zero_of_sumBy_zero _ (frSolve_stable space fixed ts) hs
    apply violates_false _ hf
    cases hv : violates (frUsed space fixed ts).1 (frUsed space fixed ts).2 s with
    | false => rfl
    | true =>
        unfold violCount at h0
        rw [hv, if_pos rfl] at h0
        exact absurd h0 Flex.one_ne_zero'

theorem frSolve_open {space fixed : Nat} {ts : List FrTrack} :
    ∀ s, s ∈ frSolve space fixed ts → s.frozen = false →
      s.base * (frUsed space fixed ts).2 ≤ (frUsed space fixed ts).1 * s.flex :=
  fun s hs hf => (((fr_find_fixed_point space fixed ts).2.2 s hs).1 hf).2

theorem frSolve_base_sum (space fixed : Nat) (ts : List FrTrack) :
    Flex.sumBy FrSlot.base (frSolve space fixed ts) = Flex.sumBy FrTrack.base ts := by
  have h := frSolve_fields space fixed ts
  have e1 := Flex.sumBy_map (fun p : Nat × Nat × Bool => p.1)
    (fun s : FrSlot => (s.base, s.flex, s.flexible)) (frSolve space fixed ts)
  have e2 := Flex.sumBy_map (fun p : Nat × Nat × Bool => p.1)
    (fun t : FrTrack => (t.base, t.flex, t.flexible)) ts
  rw [h] at e1
  exact e1.symm.trans e2

theorem fixedPart_sum_le (ss : List FrSlot) :
    Flex.sumBy FrSlot.fixedPart ss ≤ Flex.sumBy FrSlot.base ss :=
  Flex.sumBy_le_mem (fun s _ => by rw [← fixed_open_base s]; exact Nat.le_add_right _ _)

/-- With positive free space, expanding the flexible tracks never takes more than the space:
    the gutters and the used sizes fit in it. -/
theorem fr_within_space (space fixed : Nat) (ts : List FrTrack)
    (hfree : fixed + Flex.sumBy FrTrack.base ts < space) :
    fixed + Flex.sumBy id (expandFlex space fixed ts) ≤ space := by
  have hT : 0 < (frUsed space fixed ts).2 := frT_pos (frSolve space fixed ts)
  have hs := frShares_sum hT 0 (frSolve space fixed ts) frSolve_open
  unfold expandFlex
  rw [if_neg (Nat.not_le_of_gt hfree)]
  rw [Flex.pre_zero, Nat.add_zero, Nat.zero_add] at hs
  have hpre := Flex.pre_le_of_le (R := (frUsed space fixed ts).1) hT
    (frTotal_ge (Flex.sumBy FrSlot.flexPart (frSolve space fixed ts)) :
      _ ≤ (frUsed space fixed ts).2)
  have hfix : fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts) ≤ space :=
    Nat.le_trans (Nat.add_le_add_left (fixedPart_sum_le _) _)
      (Nat.le_of_lt (by rw [frSolve_base_sum]; exact hfree))
  show fixed + Flex.sumBy id (frShares (frUsed space fixed ts).1 (frUsed space fixed ts).2 0
    (frSolve space fixed ts)) ≤ space
  rw [hs, ← Nat.add_assoc]
  calc fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts) +
        Flex.pre (frUsed space fixed ts).1 (Flex.sumBy FrSlot.flexPart (frSolve space fixed ts))
          (frUsed space fixed ts).2
      ≤ fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts) +
          (space - (fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts))) :=
        Nat.add_le_add_left hpre _
    _ = space := add_sub_of_le' hfix

/-- What the search keeps when every flexible track has a flex factor of at least `1fr` and the
    base sizes fit: some flexible track stays flexible. -/
def FrKeep (space fixed : Nat) (B : Nat) (ss : List FrSlot) : Prop :=
  (∀ s, s ∈ ss → s.frozen = false → Flex.factorOne ≤ s.flex) ∧
    (∃ s, s ∈ ss ∧ s.frozen = false) ∧ Flex.sumBy FrSlot.base ss = B ∧ fixed + B ≤ space

theorem frKeep_round {space fixed B : Nat} {ss : List FrSlot} (h : FrKeep space fixed B ss) :
    FrKeep space fixed B (frRound space fixed ss) := by
  match h with
  | ⟨hge, ⟨w, hw, hwf⟩, hB, hroom⟩ =>
    refine ⟨?_, ?_, by rw [round_base]; exact hB, hroom⟩
    · intro s' hs' hf'
      match mem_frRound hs' with
      | ⟨s, hs, he⟩ =>
          rw [he, freezeIf_flex]
          rw [he] at hf'
          cases hfs : s.frozen with
          | true => rw [freezeIf_frozen_of hfs] at hf'; exact Bool.noConfusion hf'
          | false => exact hge s hs hfs
    · generalize hL : leftover space fixed ss = L
      generalize hT : frT ss = T
      cases exists_or_all (fun s => !s.frozen && !violates L T s) ss with
      | inl he =>
          match he with
          | ⟨s, hs, hp⟩ =>
              have hfs : s.frozen = false := by
                cases hq : s.frozen with
                | false => rfl
                | true => rw [hq] at hp; exact Bool.noConfusion hp
              have hvs : violates L T s = false := by
                cases hq : violates L T s with
                | false => rfl
                | true => rw [hq, hfs] at hp; exact Bool.noConfusion hp
              refine ⟨s, ?_, hfs⟩
              have hm : freezeIf L T s ∈ frRound space fixed ss := by
                show freezeIf L T s ∈ ss.map (freezeIf (leftover space fixed ss) (frT ss))
                rw [hL, hT]
                exact Flex.mem_map_of_mem _ hs
              rw [freezeIf_keep hvs] at hm
              exact hm
      | inr ha =>
          exfalso
          have hall : ∀ s, s ∈ ss → s.frozen = false → L * s.flex < s.base * T := by
            intro s hs hfs
            have hp := ha s hs
            rw [hfs] at hp
            cases hq : violates L T s with
            | true => exact (violates_true hq).2
            | false => rw [hq] at hp; exact Bool.noConfusion hp
          have hF : Flex.factorOne ≤ Flex.sumBy FrSlot.flexPart ss := by
            have hm := Flex.mem_le_sumBy FrSlot.flexPart hw
            have e : w.flexPart = w.flex := by unfold FrSlot.flexPart; rw [hwf]; rfl
            rw [e] at hm
            exact Nat.le_trans (hge w hw hwf) hm
          have hTF : T = Flex.sumBy FrSlot.flexPart ss := by
            rw [← hT]; exact frTotal_of_ge hF
          have hlt : Flex.sumBy (fun s => L * s.flexPart) ss <
              Flex.sumBy (fun s => s.openBase * T) ss := by
            apply Flex.sumBy_lt_mem _ hw
            · show L * w.flexPart < w.openBase * T
              unfold FrSlot.flexPart FrSlot.openBase
              rw [hwf]
              exact hall w hw hwf
            · intro s hs
              unfold FrSlot.flexPart FrSlot.openBase
              cases hfs : s.frozen with
              | true => show L * 0 ≤ 0 * T; rw [Nat.mul_zero]; exact Nat.zero_le _
              | false => exact Nat.le_of_lt (hall s hs hfs)
          rw [sumBy_mul_left, sumBy_mul_right, ← hTF] at hlt
          have hLB := lt_of_mul_lt_mul_right' hlt
          have hsplit : Flex.sumBy FrSlot.fixedPart ss + Flex.sumBy FrSlot.openBase ss =
              Flex.sumBy FrSlot.base ss := by
            rw [← Flex.sumBy_add]; exact Flex.sumBy_eq_mem (fun s _ => fixed_open_base s)
          have hge' : Flex.sumBy FrSlot.openBase ss ≤ L := by
            rw [← hL]
            apply le_sub_of_add_le'
            rw [Nat.add_assoc, hsplit, hB]
            exact hroom
          exact Nat.lt_irrefl _ (Nat.lt_of_lt_of_le hLB hge')

/-- 12.7 fills the space: with positive free space, when every flexible track has a flex
    factor of at least `1fr` and there is a flexible track, the gutters and the used sizes add
    up to the space exactly. -/
theorem fr_fills (space fixed : Nat) (ts : List FrTrack)
    (hfree : fixed + Flex.sumBy FrTrack.base ts < space)
    (hflex : ∀ t, t ∈ ts → t.flexible = true → Flex.factorOne ≤ t.flex)
    (hsome : ∃ t, t ∈ ts ∧ t.flexible = true) :
    fixed + Flex.sumBy id (expandFlex space fixed ts) = space := by
  have hk : FrKeep space fixed (Flex.sumBy FrTrack.base ts) (frSolve space fixed ts) := by
    apply frFind_induct space fixed _ (fun _ h => frKeep_round h)
    refine ⟨?_, ?_, ?_, Nat.le_of_lt hfree⟩
    · intro s hs hf
      match Flex.exists_of_mem_map _ hs with
      | ⟨t, ht, he⟩ =>
          rw [← he] at hf ⊢
          have hf' : (!t.flexible) = false := hf
          cases hfl : t.flexible with
          | true => exact hflex t ht hfl
          | false => rw [hfl] at hf'; exact Bool.noConfusion hf'
    · match hsome with
      | ⟨t, ht, hfl⟩ =>
          refine ⟨t.slot, Flex.mem_map_of_mem _ ht, ?_⟩
          show (!t.flexible) = false
          rw [hfl]; rfl
    · rw [Flex.sumBy_map]; rfl
  match hk with
  | ⟨hge, ⟨w, hw, hwf⟩, hB, hroom⟩ =>
    have hF : Flex.factorOne ≤ Flex.sumBy FrSlot.flexPart (frSolve space fixed ts) := by
      have hm := Flex.mem_le_sumBy FrSlot.flexPart hw
      have e : w.flexPart = w.flex := by unfold FrSlot.flexPart; rw [hwf]; rfl
      rw [e] at hm
      exact Nat.le_trans (hge w hw hwf) hm
    have hFpos : 0 < Flex.sumBy FrSlot.flexPart (frSolve space fixed ts) :=
      Nat.lt_of_lt_of_le (by decide) hF
    have hT : 0 < (frUsed space fixed ts).2 := frT_pos (frSolve space fixed ts)
    have hs := frShares_sum hT 0 (frSolve space fixed ts) frSolve_open
    rw [Flex.pre_zero, Nat.add_zero, Nat.zero_add] at hs
    have hTe : (frUsed space fixed ts).2 = Flex.sumBy FrSlot.flexPart (frSolve space fixed ts) :=
      frTotal_of_ge hF
    rw [hTe, Flex.pre_full _ hFpos] at hs
    have hfix : fixed + Flex.sumBy FrSlot.fixedPart (frSolve space fixed ts) ≤ space :=
      Nat.le_trans (Nat.add_le_add_left (fixedPart_sum_le _) _) (by rw [hB]; exact hroom)
    unfold expandFlex
    rw [if_neg (Nat.not_le_of_gt hfree)]
    rw [hTe, hs, ← Nat.add_assoc]
    exact add_sub_of_le' hfix

/-- 12.7, track by track: a non-flexible track keeps its base size; no track ends below its
    base size; a flexible track whose share at the used flex fraction `L / T` is below its base
    size keeps its base size; any other flexible track takes its share, within one unit of
    `L * flex / T` from either side. -/
theorem fr_used_sizes (space fixed : Nat) (ts : List FrTrack)
    (hfree : fixed + Flex.sumBy FrTrack.base ts < space) :
    Pw (fun t x =>
      t.base ≤ x ∧
      (t.flexible = false → x = t.base) ∧
      (t.flexible = true →
        (frUsed space fixed ts).1 * t.flex < t.base * (frUsed space fixed ts).2 → x = t.base) ∧
      (t.flexible = true →
        t.base * (frUsed space fixed ts).2 ≤ (frUsed space fixed ts).1 * t.flex →
        x * (frUsed space fixed ts).2 < (frUsed space fixed ts).1 * t.flex + (frUsed space fixed ts).2 ∧
        (frUsed space fixed ts).1 * t.flex < x * (frUsed space fixed ts).2 + (frUsed space fixed ts).2))
    ts (expandFlex space fixed ts) := by
  have hT : 0 < (frUsed space fixed ts).2 := frT_pos (frSolve space fixed ts)
  have h1 := Pw.of_map_eq (fun t : FrTrack => (t.base, t.flex, t.flexible))
    (fun s : FrSlot => (s.base, s.flex, s.flexible)) ts (frSolve space fixed ts)
    (frSolve_fields space fixed ts).symm
  have h2 := Pw.mem_left (frShares_pw hT 0 (frSolve space fixed ts) frSolve_open)
  unfold expandFlex
  rw [if_neg (Nat.not_le_of_gt hfree)]
  apply Pw.comp _ h1 h2
  intro t s x hts hsx
  injection hts with hb hrest
  injection hrest with hw hfl
  match hsx with
  | ⟨hs, hfz, hop⟩ =>
    have hfp := (fr_find_fixed_point space fixed ts).2.2 s hs
    rw [hb, hw, hfl]
    refine ⟨?_, ?_, ?_, ?_⟩
    · cases hq : s.frozen with
      | true => rw [hfz hq]; exact Nat.le_refl _
      | false =>
          have hb' := (hfp.1 hq).2
          have hx := (hop hq).2
          apply Nat.le_of_lt_succ
          apply lt_of_mul_lt_mul_right' (c := (frUsed space fixed ts).2)
          rw [Nat.succ_mul]
          exact Nat.lt_of_le_of_lt hb' hx
    · intro hf
      cases hq : s.frozen with
      | true => exact hfz hq
      | false => rw [(hfp.1 hq).1] at hf; exact Bool.noConfusion hf
    · intro _ hlt
      cases hq : s.frozen with
      | true => exact hfz hq
      | false => exact absurd (hfp.1 hq).2 (Nat.not_le_of_gt hlt)
    · intro hf hle
      cases hq : s.frozen with
      | true => exact absurd (hfp.2 hf hq) (Nat.not_lt_of_le hle)
      | false => exact hop hq

/-- With no free space the used flex fraction is zero: every track keeps its base size. -/
theorem fr_no_free_space {space fixed : Nat} {ts : List FrTrack}
    (h : space ≤ fixed + Flex.sumBy FrTrack.base ts) :
    expandFlex space fixed ts = ts.map FrTrack.base := by
  unfold expandFlex; rw [if_pos h]


/-! ### 12.7 with an indefinite free space -/

/-- A flex fraction as a ratio `(n, d)`: a track with flex factor `w` takes `n * w / d` units.
    `ratioLe a b` is `a ≤ b`. -/
def ratioLe (a b : Nat × Nat) : Bool := decide (a.1 * b.2 ≤ b.1 * a.2)

/-- 12.7, indefinite free space, first candidate: a flexible track's base size divided by its
    flex factor when that is more than one (`1fr`), else its base size. -/
def trackRatio (base flex : Nat) : Nat × Nat := (base, frTotal flex)

/-- 12.7, indefinite free space, second candidate: the size of an fr found (12.7.1) over the
    tracks an item crosses, with its max-content contribution as the space to fill and the
    gutters it crosses as fixed space. -/
def itemRatio (contribution gutters : Nat) (ts : List FrTrack) : Nat × Nat :=
  frUsed contribution gutters ts

/-- The candidates of the flexible tracks, in order. -/
def trackRatios : List FrTrack → List (Nat × Nat)
  | [] => []
  | t :: r => if t.flexible then trackRatio t.base t.flex :: trackRatios r else trackRatios r

/-- The largest candidate (zero when there is none). -/
def maxRatio : List (Nat × Nat) → Nat × Nat
  | [] => (0, Flex.factorOne)
  | q :: r => if ratioLe q (maxRatio r) = true then maxRatio r else q

/-- The used flex fraction with an indefinite free space: the largest candidate over the
    flexible tracks and over the items crossing flexible tracks (each item given as its
    max-content contribution, the gutters it crosses and the tracks it crosses). -/
def frIndefinite (ts : List FrTrack) (items : List (Nat × Nat × List FrTrack)) : Nat × Nat :=
  maxRatio (trackRatios ts ++ items.map (fun i => itemRatio i.1 i.2.1 i.2.2))

/-- A track's used size at a flex fraction `q`: its share `n * w / d` rounded to the nearest
    unit (halves up), or its base size if that is larger. -/
def frApply (q : Nat × Nat) (base flex : Nat) : Nat := maxN base ((q.1 * flex + q.2 / 2) / q.2)

/-- Every candidate has a positive divisor. -/
def PosDen (l : List (Nat × Nat)) : Prop := ∀ q, q ∈ l → 0 < q.2

theorem trackRatios_pos : ∀ ts : List FrTrack, PosDen (trackRatios ts)
  | [] => fun _ h => nomatch h
  | t :: r => by
      intro q hq
      cases hfl : t.flexible with
      | true =>
          have hq' : q ∈ trackRatio t.base t.flex :: trackRatios r := by
            have e : trackRatios (t :: r) = trackRatio t.base t.flex :: trackRatios r := by
              show (if t.flexible then _ else _) = _; rw [hfl]; rfl
            rw [← e]; exact hq
          cases hq' with
          | head _ => exact frTotal_pos _
          | tail _ hm => exact trackRatios_pos r q hm
      | false =>
          have e : trackRatios (t :: r) = trackRatios r := by
            show (if t.flexible then _ else _) = _; rw [hfl]; rfl
          rw [e] at hq
          exact trackRatios_pos r q hq

theorem mem_trackRatios {t : FrTrack} (hfl : t.flexible = true) :
    ∀ {ts : List FrTrack}, t ∈ ts → trackRatio t.base t.flex ∈ trackRatios ts
  | u :: r, hm => by
      cases hm with
      | head _ =>
          show trackRatio t.base t.flex ∈ (if t.flexible then _ else _)
          rw [hfl]; exact List.Mem.head _
      | tail _ hm' =>
          have ih := mem_trackRatios hfl hm'
          show trackRatio t.base t.flex ∈ (if u.flexible then _ else _)
          cases u.flexible with
          | true => exact List.Mem.tail _ ih
          | false => exact ih

theorem maxRatio_pos : ∀ {l : List (Nat × Nat)}, PosDen l → 0 < (maxRatio l).2
  | [], _ => by decide
  | q :: r, h => by
      show 0 < (if ratioLe q (maxRatio r) = true then maxRatio r else q).2
      cases ratioLe q (maxRatio r) with
      | true => exact maxRatio_pos (fun x hx => h x (List.Mem.tail q hx))
      | false => exact h q (List.Mem.head r)

/-- Ratios compare transitively (positive divisors). -/
theorem ratio_trans {a b c : Nat × Nat} (hb : 0 < b.2) (h1 : a.1 * b.2 ≤ b.1 * a.2)
    (h2 : b.1 * c.2 ≤ c.1 * b.2) : a.1 * c.2 ≤ c.1 * a.2 := by
  apply le_of_mul_le_mul_right' hb
  calc a.1 * c.2 * b.2 = a.1 * b.2 * c.2 := mul_right_comm' _ _ _
    _ ≤ b.1 * a.2 * c.2 := Nat.mul_le_mul_right _ h1
    _ = b.1 * c.2 * a.2 := mul_right_comm' _ _ _
    _ ≤ c.1 * b.2 * a.2 := Nat.mul_le_mul_right _ h2
    _ = c.1 * a.2 * b.2 := mul_right_comm' _ _ _

/-- The used flex fraction is at least every candidate. -/
theorem maxRatio_ge : ∀ {l : List (Nat × Nat)}, PosDen l →
    ∀ q, q ∈ l → q.1 * (maxRatio l).2 ≤ (maxRatio l).1 * q.2
  | q :: r, h, x, hx => by
      have hr : PosDen r := fun y hy => h y (List.Mem.tail q hy)
      have ih := maxRatio_ge hr
      show x.1 * (if ratioLe q (maxRatio r) = true then maxRatio r else q).2 ≤
        (if ratioLe q (maxRatio r) = true then maxRatio r else q).1 * x.2
      cases hle : ratioLe q (maxRatio r) with
      | true =>
          rw [if_pos rfl]
          cases hx with
          | head _ => exact of_decide_eq_true hle
          | tail _ hm => exact ih x hm
      | false =>
          rw [if_neg (fun h' => Bool.noConfusion h')]
          have hlt : (maxRatio r).1 * q.2 < q.1 * (maxRatio r).2 :=
            Nat.lt_of_not_le (fun h' => by
              have := decide_eq_true h'
              unfold ratioLe at hle
              rw [this] at hle
              exact Bool.noConfusion hle)
          cases hx with
          | head _ => exact Nat.le_refl _
          | tail _ hm =>
              cases r with
              | nil => exact nomatch hm
              | cons y r' =>
                  exact ratio_trans (maxRatio_pos hr) (ih x hm) (Nat.le_of_lt hlt)

theorem frIndefinite_pos (ts : List FrTrack) (items : List (Nat × Nat × List FrTrack)) :
    0 < (frIndefinite ts items).2 := by
  apply maxRatio_pos
  intro q hq
  cases (PrintPdf.mem_append_iff q _ _).mp hq with
  | inl h => exact trackRatios_pos ts q h
  | inr h =>
      match Flex.exists_of_mem_map _ h with
      | ⟨i, _, he⟩ => rw [← he]; exact frT_pos _


theorem frApply_ge_base (q : Nat × Nat) (base flex : Nat) : base ≤ frApply q base flex :=
  le_maxN_left _ _

/-- The rounding of `frApply`: the share is `n * w / d` to within half a unit. -/
theorem frApply_round {q : Nat × Nat} (hq : 0 < q.2) (flex : Nat) :
    (q.1 * flex + q.2 / 2) / q.2 * q.2 ≤ q.1 * flex + q.2 / 2 ∧
      q.1 * flex + q.2 / 2 < (q.1 * flex + q.2 / 2) / q.2 * q.2 + q.2 := by
  refine ⟨Flex.div_mul_le' _ _ hq, ?_⟩
  have h := Flex.lt_div_succ_mul (q.1 * flex + q.2 / 2) q.2 hq
  rw [Nat.succ_mul] at h
  exact h

/-- With an indefinite free space every flexible track with a flex factor of at least `1fr`
    takes exactly its rounded share at the used flex fraction: its own candidate is at most the
    used fraction, so its share is never below its base size, and the used sizes of such tracks
    are in proportion to their flex factors. -/
theorem fr_indefinite_share (ts : List FrTrack) (items : List (Nat × Nat × List FrTrack))
    {t : FrTrack} (ht : t ∈ ts) (hfl : t.flexible = true) (hw : Flex.factorOne ≤ t.flex) :
    frApply (frIndefinite ts items) t.base t.flex =
      ((frIndefinite ts items).1 * t.flex + (frIndefinite ts items).2 / 2) /
        (frIndefinite ts items).2 := by
  have hpos : PosDen (trackRatios ts ++ items.map (fun i => itemRatio i.1 i.2.1 i.2.2)) := by
    intro q hq
    cases (PrintPdf.mem_append_iff q _ _).mp hq with
    | inl h => exact trackRatios_pos ts q h
    | inr h =>
        match Flex.exists_of_mem_map _ h with
        | ⟨i, _, he⟩ => rw [← he]; exact frT_pos _
  have hm : trackRatio t.base t.flex ∈
      trackRatios ts ++ items.map (fun i => itemRatio i.1 i.2.1 i.2.2) :=
    (PrintPdf.mem_append_iff _ _ _).mpr (Or.inl (mem_trackRatios hfl ht))
  have hge : (trackRatio t.base t.flex).1 * (frIndefinite ts items).2 ≤
      (frIndefinite ts items).1 * (trackRatio t.base t.flex).2 := maxRatio_ge hpos _ hm
  have hd := frIndefinite_pos ts items
  generalize frIndefinite ts items = q at hge hd ⊢
  have hge' : t.base * q.2 ≤ q.1 * t.flex := by
    have e : (trackRatio t.base t.flex).2 = t.flex := frTotal_of_ge hw
    rw [e] at hge
    exact (hge : t.base * q.2 ≤ q.1 * t.flex)
  unfold frApply
  apply maxN_of_le
  apply Flex.le_div_of_mul_le hd
  exact Nat.le_trans hge' (Nat.le_add_right _ _)

/-! ### Stretching `auto` tracks (CSS Grid 12.8) -/

/-- The tracks with an `auto` max track sizing function, counted. -/
def autoCount : List (Nat × Bool) → Nat
  | [] => 0
  | (_, a) :: r => (if a then 1 else 0) + autoCount r

/-- 12.8: the remaining positive free space divided equally among the `auto` tracks (each
    track a size and whether its max track sizing function is `auto`); `i` counts the `auto`
    tracks before. Shares are cumulative-rounded, so they add up to the free space. -/
def stretch (free k : Nat) : Nat → List (Nat × Bool) → List Nat
  | _, [] => []
  | i, (x, a) :: r =>
      (if a then x + Flex.shareOf free i 1 k else x) :: stretch free k (if a then i + 1 else i) r

def stretchAuto (free : Nat) (ts : List (Nat × Bool)) : List Nat := stretch free (autoCount ts) 0 ts

theorem stretch_sum (free k : Nat) :
    ∀ (i : Nat) (ts : List (Nat × Bool)),
      Flex.sumBy id (stretch free k i ts) + Flex.pre free i k =
        Flex.sumBy Prod.fst ts + Flex.pre free (i + autoCount ts) k
  | i, [] => by
      show 0 + Flex.pre free i k = 0 + Flex.pre free (i + 0) k
      rw [Nat.add_zero]
  | i, (x, a) :: r => by
      show (if a then x + Flex.shareOf free i 1 k else x) +
          Flex.sumBy id (stretch free k (if a then i + 1 else i) r) + Flex.pre free i k =
        x + Flex.sumBy Prod.fst r + Flex.pre free (i + ((if a then 1 else 0) + autoCount r)) k
      cases a with
      | true =>
          have ih := stretch_sum free k (i + 1) r
          rw [if_pos rfl, if_pos rfl, if_pos rfl, Nat.add_assoc x, Nat.add_assoc x,
            Nat.add_right_comm (Flex.shareOf free i 1 k), Flex.shareOf_add,
            Nat.add_comm (Flex.pre free (i + 1) k), ih, ← Nat.add_assoc i 1, Nat.add_assoc x]
      | false =>
          have ih := stretch_sum free k i r
          rw [if_neg (fun h => Bool.noConfusion h), if_neg (fun h => Bool.noConfusion h),
            if_neg (fun h => Bool.noConfusion h), Nat.zero_add, Nat.add_assoc, ih, ← Nat.add_assoc]

/-- 12.8 distributes the whole free space when there is an `auto` track. -/
theorem stretch_fills (free : Nat) (ts : List (Nat × Bool)) (hk : 0 < autoCount ts) :
    Flex.sumBy id (stretchAuto free ts) = Flex.sumBy Prod.fst ts + free := by
  have h := stretch_sum free (autoCount ts) 0 ts
  rw [Flex.pre_zero, Nat.add_zero, Nat.zero_add, Flex.pre_full free hk] at h
  exact h

/-- 12.8, track by track: a track that is not `auto` keeps its size; an `auto` track grows by
    an equal share of the free space, within one unit of `free / k` from either side. -/
theorem stretch_even (free k : Nat) (hk : 0 < k) :
    ∀ (i : Nat) (ts : List (Nat × Bool)),
      Pw (fun t x => (t.2 = false → x = t.1) ∧
        (t.2 = true → t.1 ≤ x ∧ (x - t.1) * k < free + k ∧ free < (x - t.1) * k + k))
        ts (stretch free k i ts)
  | _, [] => Pw.nil
  | i, (x, a) :: r => by
      apply Pw.cons _ (stretch_even free k hk _ r)
      constructor
      · intro ha
        show (if a then x + Flex.shareOf free i 1 k else x) = x
        have ha' : a = false := ha
        rw [ha']; rfl
      · intro ha
        have ha' : a = true := ha
        show x ≤ (if a then x + Flex.shareOf free i 1 k else x) ∧ _
        rw [ha', if_pos rfl, Nat.add_comm x, Arith.add_sub_cancel]
        have hp := Flex.share_proportional free i 1 hk
        rw [Nat.mul_one] at hp
        exact ⟨Nat.le_add_left _ _, hp⟩


/-! ### Maximizing tracks (CSS Grid 12.6) -/

/-- A track in 12.6 as a flex item of `Flex.resolveLine`: growing from its base size with flex
    factor `1fr`, never above its growth limit. Equal flex factors distribute the free space
    equally, and an item clamped at its max is frozen while the others keep growing, which is
    12.6's "freezing tracks as they reach their growth limits (and continuing to grow the
    unfrozen tracks as needed)". -/
def maxItem (s : Sizes) : Flex.Item := ⟨s.base, s.base, some (finishLimit s), Flex.factorOne, 0⟩

/-- 12.6: with positive free space (the space less the gutters and the base sizes), the free
    space is distributed equally to the base sizes up to the growth limits; otherwise the base
    sizes are kept. -/
def maximize (space gaps : Nat) (ss : List Sizes) : List Nat :=
  if gaps + Flex.sumBy Sizes.base ss < space then Flex.resolveLine space gaps (ss.map maxItem)
  else ss.map Sizes.base

theorem maxItem_hypo {s : Sizes} (hs : s.ok) : (maxItem s).hypo = s.base := by
  have hc : Flex.capAt (some (finishLimit s)) s.base = s.base := by
    show (if s.base ≤ finishLimit s then s.base else finishLimit s) = s.base
    rw [if_pos (finishLimit_ge hs)]
  show Flex.clampSize s.base (some (finishLimit s)) s.base = s.base
  unfold Flex.clampSize
  rw [hc, if_pos (Nat.le_refl _)]

/-- 12.6 never takes more than the free space. -/
theorem maximize_within_space (space gaps : Nat) (ss : List Sizes) (hok : ∀ s, s ∈ ss → s.ok)
    (hfree : gaps + Flex.sumBy Sizes.base ss < space) :
    gaps + Flex.sumBy id (maximize space gaps ss) ≤ space := by
  unfold maximize
  rw [if_pos hfree]
  apply Flex.flex_grow_never_exceeds_free_space
  apply (Flex.growMode_iff _ _ _).mpr
  rw [Flex.sumBy_map]
  have e : Flex.sumBy (fun s => (maxItem s).hypo) ss = Flex.sumBy Sizes.base ss :=
    Flex.sumBy_eq_mem (fun s hs => maxItem_hypo (hok s hs))
  rw [e]
  exact hfree

/-- 12.6, track by track: every track ends between its base size and its growth limit. -/
theorem maximize_bounds (space gaps : Nat) (ss : List Sizes) (hok : ∀ s, s ∈ ss → s.ok) :
    Pw (fun s x => s.base ≤ x ∧ x ≤ finishLimit s) ss (maximize space gaps ss) := by
  unfold maximize
  by_cases hfree : gaps + Flex.sumBy Sizes.base ss < space
  · rw [if_pos hfree]
    have h1 := Pw.mem_left (Pw.of_map_eq maxItem Flex.Slot.item ss
      (Flex.resolveSlots space gaps (ss.map maxItem))
      (by rw [Flex.resolveSlots_items]))
    have h2 := Pw.mem_left
      (Pw.of_map Flex.Slot.final (Flex.resolveSlots space gaps (ss.map maxItem)))
    apply Pw.comp _ h1 h2
    intro s sl x hs hx
    have hm := Flex.flex_min_max_respected space gaps (ss.map maxItem) sl hx.1
    rw [← hs.2] at hm
    rw [hx.2]
    exact ⟨hm.1, hm.2 (finishLimit s) rfl (finishLimit_ge (hok s hs.1))⟩
  · rw [if_neg hfree]
    apply Pw.imp _ (Pw.mem_left (Pw.of_map Sizes.base ss))
    intro s x h
    rw [h.2]
    exact ⟨Nat.le_refl _, finishLimit_ge (hok s h.1)⟩


/-! ### Track positions: sizes and gutters (CSS Grid 11.1 and 12.1) -/

/-- The start of each track from the grid's start edge `o`: each track starts one gutter `g`
    after the end of the track before it (`grid_next_start`). -/
def starts (g : Nat) : Nat → List Nat → List Nat
  | _, [] => []
  | o, x :: r => o :: starts g (o + x + g) r

/-- The `k`-th element of a list, zero past its end. -/
def nth : List Nat → Nat → Nat
  | [], _ => 0
  | x :: _, 0 => x
  | _ :: r, k + 1 => nth r k

/-- Grid line `a`'s position: the sizes of the tracks before it and one gutter after each. -/
def lineStart (g o : Nat) (l : List Nat) (a : Nat) : Nat := o + Flex.sumBy id (l.take a) + a * g

/-- The size of the grid area that spans `n ≥ 1` tracks from line `a`: their sizes and the
    `n - 1` gutters between them (`grid_span_size`). -/
def spanSize (g : Nat) (l : List Nat) (a n : Nat) : Nat :=
  Flex.sumBy id ((l.drop a).take n) + (n - 1) * g

theorem lineStart_cons (g o x : Nat) (r : List Nat) (a : Nat) :
    lineStart g o (x :: r) (a + 1) = lineStart g (o + x + g) r a := by
  show o + (x + Flex.sumBy id (r.take a)) + (a + 1) * g = o + x + g + Flex.sumBy id (r.take a) + a * g
  generalize Flex.sumBy id (r.take a) = S
  rw [Nat.succ_mul, ← Nat.add_assoc o x, ← Nat.add_assoc (o + x + S), Nat.add_right_comm (o + x) g,
    Nat.add_right_comm (o + x + S) g]

/-- The loop's starts are the closed form: track `a` starts at grid line `a`. -/
theorem starts_nth (g : Nat) :
    ∀ (o : Nat) (l : List Nat) (a : Nat), a < l.length → nth (starts g o l) a = lineStart g o l a
  | _, [], _, h => absurd h (Nat.not_lt_zero _)
  | o, _ :: _, 0, _ => by
      show o = o + 0 + 0 * g
      rw [Nat.zero_mul]
      rfl
  | o, x :: r, a + 1, h => by
      show nth (starts g (o + x + g) r) a = lineStart g o (x :: r) (a + 1)
      rw [lineStart_cons]
      exact starts_nth g (o + x + g) r a (Nat.lt_of_succ_lt_succ h)

theorem starts_length (g : Nat) : ∀ (o : Nat) (l : List Nat), (starts g o l).length = l.length
  | _, [] => rfl
  | o, _ :: r => by
      show (starts g _ r).length + 1 = r.length + 1
      rw [starts_length g _ r]

theorem sum_take_add : ∀ (l : List Nat) (a n : Nat),
    Flex.sumBy id (l.take (a + n)) = Flex.sumBy id (l.take a) + Flex.sumBy id ((l.drop a).take n)
  | l, 0, n => by
      rw [Nat.zero_add]
      show Flex.sumBy id (l.take n) = 0 + Flex.sumBy id (l.take n)
      rw [Nat.zero_add]
  | [], a + 1, n => by
      rw [Nat.add_right_comm]
      show (0 : Nat) = 0 + Flex.sumBy id (([] : List Nat).take n)
      cases n with
      | zero => rfl
      | succ k => rfl
  | x :: r, a + 1, n => by
      rw [Nat.add_right_comm]
      show x + Flex.sumBy id (r.take (a + n)) = x + Flex.sumBy id (r.take a) +
        Flex.sumBy id ((r.drop a).take n)
      rw [sum_take_add r a n, Nat.add_assoc]

/-- An item spanning `n ≥ 1` tracks from line `a` ends exactly one gutter before line `a + n`:
    its area is the tracks it spans and the gutters between them, nothing more. -/
theorem span_end (g o : Nat) (l : List Nat) (a n : Nat) (hn : 1 ≤ n) :
    lineStart g o l a + spanSize g l a n + g = lineStart g o l (a + n) := by
  unfold lineStart spanSize
  rw [sum_take_add]
  have e : (n - 1) * g + g = n * g := by
    rw [← Nat.succ_mul, Nat.succ_eq_add_one, Arith.sub_add_cancel n 1 hn]
  have e2 : (a + n) * g = a * g + n * g := Flex.add_mul' a n g
  rw [e2, ← e]
  generalize Flex.sumBy id (l.take a) = A
  generalize Flex.sumBy id ((l.drop a).take n) = B
  generalize (n - 1) * g = C
  generalize a * g = D
  rw [← Nat.add_assoc (o + A + D) B C, Nat.add_right_comm (o + A) D B,
    ← Nat.add_assoc o A B, ← Nat.add_assoc (o + A + B) D, ← Nat.add_assoc (o + A + B + D) C]

/-- Two items side by side, one spanning from line `a` to `a + n` and the next from `a + n`,
    are separated by exactly one gutter. -/
theorem adjacent_gap (g o : Nat) (l : List Nat) (a n : Nat) (hn : 1 ≤ n) :
    lineStart g o l (a + n) = lineStart g o l a + spanSize g l a n + g :=
  (span_end g o l a n hn).symm

/-- Grid lines never go backwards. -/
theorem lineStart_mono (g o : Nat) (l : List Nat) {a b : Nat} (h : a ≤ b) :
    lineStart g o l a ≤ lineStart g o l b := by
  have e : b = a + (b - a) := (add_sub_of_le' h).symm
  rw [e]
  unfold lineStart
  rw [sum_take_add, Flex.add_mul']
  exact Nat.add_le_add (Nat.add_le_add_left (Nat.le_add_right _ _) o) (Nat.le_add_right _ _)

theorem take_length' : ∀ l : List Nat, l.take l.length = l
  | [] => rfl
  | x :: r => by
      show x :: r.take r.length = x :: r
      rw [take_length' r]

/-- The whole grid: all tracks and the gutters between them. -/
theorem extent_formula (g o : Nat) (l : List Nat) (hl : 1 ≤ l.length) :
    lineStart g o l 0 + spanSize g l 0 l.length + g = o + Flex.sumBy id l + l.length * g := by
  rw [span_end g o l 0 l.length hl, Nat.zero_add]
  unfold lineStart
  rw [take_length']

/-! ### `repeat()` (CSS Grid 7.2.3) -/

/-- `repeat(n, tracks)`: the tracks written out `n` times. -/
def repeatN {α : Type} (l : List α) : Nat → List α
  | 0 => []
  | k + 1 => l ++ repeatN l k

theorem length_append' {α : Type} : ∀ (a b : List α), (a ++ b).length = a.length + b.length
  | [], b => (Nat.zero_add _).symm
  | _ :: r, b => by
      show (r ++ b).length + 1 = r.length + 1 + b.length
      rw [length_append' r b, Nat.add_right_comm]

theorem length_repeatN {α : Type} (l : List α) : ∀ n, (repeatN l n).length = n * l.length
  | 0 => (Nat.zero_mul _).symm
  | k + 1 => by
      show (l ++ repeatN l k).length = (k + 1) * l.length
      rw [length_append', length_repeatN l k, Nat.succ_mul, Nat.add_comm]

/-- 7.2.3.2: the number of repetitions of `repeat(auto-fill, …)` or `repeat(auto-fit, …)`:
    the largest positive `k` for which the grid fits the space, one when even one does not.
    `base` is the other tracks' sizes plus one gutter each, `unit` one repetition's sizes
    (each floored at 1px) plus one gutter each; `k` repetitions fit when
    `base + k * unit ≤ avail + gap` (the grid has one gutter fewer than tracks). -/
def autoRepeat (avail gap base unit : Nat) : Nat :=
  if unit = 0 then 1 else if (avail + gap - base) / unit = 0 then 1 else (avail + gap - base) / unit

theorem autoRepeat_pos (avail gap base unit : Nat) : 1 ≤ autoRepeat avail gap base unit := by
  unfold autoRepeat
  by_cases hu : unit = 0
  · rw [if_pos hu]; exact Nat.le_refl 1
  · rw [if_neg hu]
    by_cases hz : (avail + gap - base) / unit = 0
    · rw [if_pos hz]; exact Nat.le_refl 1
    · rw [if_neg hz]; exact Nat.pos_of_ne_zero hz

/-- The repetitions fit, unless only the forced single repetition is used. -/
theorem autoRepeat_fits {avail gap base unit : Nat} (hu : 0 < unit)
    (h : 1 < autoRepeat avail gap base unit ∨ base + unit ≤ avail + gap) :
    base + autoRepeat avail gap base unit * unit ≤ avail + gap := by
  have hdiv : (avail + gap - base) / unit * unit ≤ avail + gap - base :=
    Flex.div_mul_le' _ _ hu
  unfold autoRepeat at h ⊢
  rw [if_neg (Nat.ne_of_gt hu)] at h ⊢
  by_cases hz : (avail + gap - base) / unit = 0
  · rw [if_pos hz] at h ⊢
    cases h with
    | inl h1 => exact absurd h1 (Nat.lt_irrefl 1)
    | inr h2 => rw [Nat.one_mul]; exact h2
  · rw [if_neg hz] at h ⊢
    have hb : base ≤ avail + gap := by
      apply Nat.le_of_not_lt
      intro hlt
      rw [Arith.sub_eq_zero_of_le _ _ (Nat.le_of_lt hlt), Flex.zero_div' unit hu] at hz
      exact hz rfl
    have e := Nat.add_le_add_left hdiv base
    rw [add_sub_of_le' hb] at e
    exact e

/-- One more repetition would not fit. -/
theorem autoRepeat_max {avail gap base unit : Nat} (hu : 0 < unit) :
    avail + gap < base + (autoRepeat avail gap base unit + 1) * unit := by
  have hlt := Flex.lt_div_succ_mul (avail + gap - base) unit hu
  have hk : (avail + gap - base) / unit ≤ autoRepeat avail gap base unit := by
    unfold autoRepeat
    rw [if_neg (Nat.ne_of_gt hu)]
    by_cases hz : (avail + gap - base) / unit = 0
    · rw [if_pos hz, hz]; exact Nat.zero_le 1
    · rw [if_neg hz]; exact Nat.le_refl _
  have h2 : avail + gap - base < (autoRepeat avail gap base unit + 1) * unit :=
    Nat.lt_of_lt_of_le hlt (Nat.mul_le_mul_right unit (Nat.succ_le_succ hk))
  cases Nat.le_total base (avail + gap) with
  | inl hb =>
      have e := Nat.add_lt_add_left h2 base
      rw [add_sub_of_le' hb] at e
      exact e
  | inr hb =>
      exact Nat.lt_of_le_of_lt hb (Nat.lt_add_of_pos_right
        (Nat.mul_pos (Nat.succ_pos _) hu))


/-! ### Line-based placement (CSS Grid 8.3 and 8.3.1) -/

/-- Grid line `k` (a CSS `<integer>`, `neg` when negative) of an explicit grid with `lines`
    lines, as an index from the first line of the implicit grid, which has `origin` implicit
    lines before the explicit grid's first line. A positive `k` counts from the explicit grid's
    start edge, a negative one from its end edge. `none` for the invalid `0`, and for a negative
    line before the implicit grid's first line (the origin must grow by `lineDeficit`). -/
def lineIndex (origin lines : Nat) (neg : Bool) (k : Nat) : Option Nat :=
  if k = 0 then none
  else if neg then (if k ≤ origin + lines then some (origin + lines - k) else none)
  else some (origin + k - 1)

/-- How many implicit lines line `k` needs before the explicit grid. -/
def lineDeficit (lines : Nat) (neg : Bool) (k : Nat) : Nat := if neg then k - lines else 0

/-- `grid_line`'s fields: whether the line resolves, and its index (zero when it does not). -/
def lineFields (origin lines : Nat) (neg : Bool) (k : Nat) : Bool × Nat :=
  match lineIndex origin lines neg k with
  | none => (false, 0)
  | some i => (true, i)

theorem line_first (origin lines : Nat) : lineIndex origin lines false 1 = some origin := rfl

theorem line_last (origin lines : Nat) (h : 1 ≤ lines) :
    lineIndex origin lines true 1 = some (origin + lines - 1) := by
  unfold lineIndex
  rw [if_neg (fun e => Nat.noConfusion e), if_pos rfl,
    if_pos (Nat.le_trans h (Nat.le_add_left _ _))]

/-- Line `k` from the start edge and line `lines + 1 - k` from the end edge are the same line. -/
theorem line_both_ends (origin lines k : Nat) (h1 : 1 ≤ k) (h2 : k ≤ lines) :
    lineIndex origin lines false k = lineIndex origin lines true (lines + 1 - k) := by
  have hk0 : k ≠ 0 := Nat.ne_of_gt h1
  have hj : lines + 1 - k = lines - k + 1 := Arith.succ_sub lines k h2
  have hj0 : lines + 1 - k ≠ 0 := by rw [hj]; exact fun e => Nat.noConfusion e
  have hjle : lines + 1 - k ≤ origin + lines := by
    rw [hj]
    exact Nat.le_trans (Nat.succ_le_of_lt (Nat.lt_of_lt_of_le (Nat.sub_lt
      (Nat.lt_of_lt_of_le h1 h2) h1) (Nat.le_refl lines))) (Nat.le_add_left _ _)
  unfold lineIndex
  rw [if_neg hk0, if_neg hj0, if_neg (fun e => Bool.noConfusion e), if_pos rfl, if_pos hjle]
  apply congrArg some
  have e1 : origin + k - 1 + 1 = origin + k :=
    Arith.sub_add_cancel _ 1 (Nat.le_trans h1 (Nat.le_add_left _ _))
  have e2 : origin + lines - (lines + 1 - k) + (lines + 1 - k) = origin + lines :=
    Arith.sub_add_cancel _ _ hjle
  have e3 : origin + k - 1 + (lines + 1 - k) = origin + lines := by
    rw [hj, Nat.add_comm (lines - k) 1, ← Nat.add_assoc, e1, Nat.add_assoc, add_sub_of_le' h2]
  have e := e3.trans e2.symm
  exact Nat.le_antisymm (Arith.le_of_add_le_add_right _ (Nat.le_of_eq e))
    (Arith.le_of_add_le_add_right _ (Nat.le_of_eq e.symm))

/-- Consecutive positive integers name consecutive lines. -/
theorem line_next (origin lines k : Nat) :
    lineIndex origin lines false (k + 1) = some (origin + k) := by
  unfold lineIndex
  rw [if_neg (fun e => Nat.noConfusion e), if_neg (fun e => Bool.noConfusion e),
    ← Nat.add_assoc, Arith.add_sub_cancel]

/-- A negative line resolves once the origin covers its deficit. -/
theorem line_neg_resolves {origin lines k : Nat} (hk : 1 ≤ k) (h : lineDeficit lines true k ≤ origin) :
    lineIndex origin lines true k = some (origin + lines - k) := by
  unfold lineIndex
  have hle : k ≤ origin + lines := by
    have h' : k - lines ≤ origin := h
    have := Nat.add_le_add_right h' lines
    exact Nat.le_trans (by
      cases Nat.le_total k lines with
      | inl hkl => exact Nat.le_trans hkl (Nat.le_add_left _ _)
      | inr hlk => rw [Arith.sub_add_cancel k lines hlk]; exact Nat.le_refl k) this
  rw [if_neg (Nat.ne_of_gt hk), if_pos rfl, if_pos hle]

/-- One end of a placement (`grid-row-start`, `grid-column-end`, …) with lines resolved:
    `auto`, a line index, or `span n`. -/
inductive Edge where
  | auto
  | line (i : Nat)
  | span (n : Nat)

/-- An item's placement in one axis: auto-placed with a span, or a definite start line and
    span. -/
inductive Place where
  | auto (span : Nat)
  | fixed (start span : Nat)

/-- `span 0` does not parse; a span is at least one. -/
def spanOf (n : Nat) : Nat := if n = 0 then 1 else n

/-- 8.3.1 conflict handling: two lines in the wrong order swap and two equal lines drop the
    end line; two spans drop the end span; a lone line spans one track; a lone span or nothing
    leaves the item to auto-placement with that span (default one). A start span against an
    end line ends at that line. -/
def axisPlace : Edge → Edge → Place
  | .line a, .line b => if a < b then .fixed a (b - a) else if b < a then .fixed b (a - b) else .fixed a 1
  | .line a, .auto => .fixed a 1
  | .line a, .span n => .fixed a (spanOf n)
  | .auto, .line b => .fixed (b - 1) 1
  | .span n, .line b => .fixed (b - spanOf n) (spanOf n)
  | .auto, .auto => .auto 1
  | .auto, .span n => .auto (spanOf n)
  | .span n, .auto => .auto (spanOf n)
  | .span n, .span _ => .auto (spanOf n)

/-- How many implicit lines a placement needs before line `0` (an end line with a span or an
    `auto` start reaching before it); the origin grows by the largest of these. -/
def axisDeficit : Edge → Edge → Nat
  | .auto, .line b => 1 - b
  | .span n, .line b => spanOf n - b
  | .auto, .auto => 0
  | .auto, .span _ => 0
  | .line _, _ => 0
  | .span _, .auto => 0
  | .span _, .span _ => 0

def Place.span : Place → Nat
  | .auto n => n
  | .fixed _ n => n

theorem spanOf_pos (n : Nat) : 1 ≤ spanOf n := by
  unfold spanOf
  by_cases h : n = 0
  · rw [if_pos h]; exact Nat.le_refl 1
  · rw [if_neg h]; exact Nat.pos_of_ne_zero h

theorem sub_pos_of_lt'' {a b : Nat} (h : a < b) : 1 ≤ b - a := Flex.sub_pos_of_lt' h

/-- Every placement spans at least one track. -/
theorem place_span_pos : ∀ s e : Edge, 1 ≤ (axisPlace s e).span
  | .line a, .line b => by
      show 1 ≤ (if a < b then Place.fixed a (b - a) else if b < a then Place.fixed b (a - b)
        else Place.fixed a 1).span
      by_cases h1 : a < b
      · rw [if_pos h1]; exact sub_pos_of_lt'' h1
      · rw [if_neg h1]
        by_cases h2 : b < a
        · rw [if_pos h2]; exact sub_pos_of_lt'' h2
        · rw [if_neg h2]; exact Nat.le_refl 1
  | .line _, .auto => Nat.le_refl 1
  | .line _, .span n => spanOf_pos n
  | .auto, .line _ => Nat.le_refl 1
  | .span n, .line _ => spanOf_pos n
  | .auto, .auto => Nat.le_refl 1
  | .auto, .span n => spanOf_pos n
  | .span n, .auto => spanOf_pos n
  | .span n, .span _ => spanOf_pos n

/-- Two lines give the area between them, whichever is written first. -/
theorem place_lines_symm (a b : Nat) :
    axisPlace (.line a) (.line b) = axisPlace (.line b) (.line a) := by
  show (if a < b then Place.fixed a (b - a) else if b < a then Place.fixed b (a - b)
      else Place.fixed a 1) =
    (if b < a then Place.fixed b (a - b) else if a < b then Place.fixed a (b - a)
      else Place.fixed b 1)
  by_cases h1 : a < b
  · rw [if_pos h1, if_neg (Nat.lt_asymm h1), if_pos h1]
  · by_cases h2 : b < a
    · rw [if_neg h1, if_pos h2, if_pos h2]
    · rw [if_neg h1, if_neg h2, if_neg h2, if_neg h1,
        Nat.le_antisymm (Nat.le_of_not_lt h2) (Nat.le_of_not_lt h1)]

theorem place_lines_lt {a b : Nat} (h : a < b) :
    axisPlace (.line a) (.line b) = .fixed a (b - a) := by
  show (if a < b then Place.fixed a (b - a) else _) = _
  rw [if_pos h]

/-- An end line with an `auto` or span start: the area ends at that line once the origin
    covers the deficit. -/
theorem place_end_line (s : Edge) (b : Nat) (hs : ∀ i, s ≠ .line i)
    (hd : axisDeficit s (.line b) = 0) :
    ∃ st n, axisPlace s (.line b) = .fixed st n ∧ st + n = b := by
  cases s with
  | auto =>
      refine ⟨b - 1, 1, rfl, ?_⟩
      have h : 1 ≤ b := by
        apply Nat.le_of_not_lt
        intro hlt
        have h0 : b = 0 := Nat.eq_zero_of_le_zero (Nat.le_of_lt_succ hlt)
        have : axisDeficit .auto (.line b) = 1 := by show 1 - b = 1; rw [h0]
        rw [this] at hd
        exact Nat.noConfusion hd
      exact Arith.sub_add_cancel b 1 h
  | line i => exact absurd rfl (hs i)
  | span n =>
      refine ⟨b - spanOf n, spanOf n, rfl, ?_⟩
      have h : spanOf n ≤ b := by
        apply Nat.le_of_not_lt
        intro hlt
        have : axisDeficit (.span n) (.line b) = spanOf n - b := rfl
        rw [this] at hd
        exact Nat.lt_irrefl 0 (Nat.lt_of_lt_of_le (Flex.sub_pos_of_lt' hlt) (Nat.le_of_eq hd))
      exact Arith.sub_add_cancel b _ h

/-- Two spans: the end span is ignored. -/
theorem place_span_span (n m : Nat) : axisPlace (.span n) (.span m) = .auto (spanOf n) := rfl

/-- The codes a kernel receives for an edge: kind `0` auto, `1` line, `2` span. -/
def Edge.ofCode (k v : Nat) : Edge := if k = 1 then .line v else if k = 2 then .span v else .auto

/-- `grid_axis_place`'s fields: whether the placement is definite, its start and its span. -/
def placeFields (sk sv ek ev : Nat) : Bool × Nat × Nat :=
  match axisPlace (Edge.ofCode sk sv) (Edge.ofCode ek ev) with
  | .auto n => (false, 0, n)
  | .fixed st n => (true, st, n)

/-- `grid_axis_deficit`. -/
def deficitFields (sk sv ek ev : Nat) : Nat := axisDeficit (Edge.ofCode sk sv) (Edge.ofCode ek ev)


/-! ### Auto-placement (CSS Grid 8.5, `grid-auto-flow: row`, sparse) -/

/-- A grid area: its first row line and row span, its first column line and column span. -/
structure Area where
  row : Nat
  rows : Nat
  col : Nat
  cols : Nat

/-- The cell in row `r` and column `c` is part of the area. -/
def Area.has (a : Area) (r c : Nat) : Prop :=
  a.row ≤ r ∧ r < a.row + a.rows ∧ a.col ≤ c ∧ c < a.col + a.cols

/-- Two runs of lines `[a, a + n)` and `[b, b + m)` share a track (`grid_meet`). -/
def meet (a n b m : Nat) : Bool := decide (a < b + m) && decide (b < a + n)

/-- Two areas share a cell. -/
def Area.overlaps (x y : Area) : Bool :=
  meet x.row x.rows y.row y.rows && meet x.col x.cols y.col y.cols

/-- The area shares no cell with any area of the list (the occupied cells). -/
def clear : List Area → Area → Bool
  | [], _ => true
  | y :: r, x => !(x.overlaps y) && clear r x

theorem meet_of_common {a n b m i : Nat} (h1 : a ≤ i) (h2 : i < a + n) (h3 : b ≤ i)
    (h4 : i < b + m) : meet a n b m = true := by
  unfold meet
  rw [decide_eq_true (Nat.lt_of_le_of_lt h1 h4), decide_eq_true (Nat.lt_of_le_of_lt h3 h2)]
  rfl

theorem common_of_meet {a n b m : Nat} (hn : 1 ≤ n) (hm : 1 ≤ m) (h : meet a n b m = true) :
    ∃ i, a ≤ i ∧ i < a + n ∧ b ≤ i ∧ i < b + m := by
  have h' := (PrintPdf.and_true_iff _ _).mp h
  have hab : a < b + m := of_decide_eq_true h'.1
  have hba : b < a + n := of_decide_eq_true h'.2
  cases Nat.le_total a b with
  | inl hle => exact ⟨b, hle, hba, Nat.le_refl b, Nat.lt_of_lt_of_le (Nat.lt_succ_self b) (Nat.add_le_add_left hm b)⟩
  | inr hle => exact ⟨a, Nat.le_refl a, Nat.lt_of_lt_of_le (Nat.lt_succ_self a) (Nat.add_le_add_left hn a), hle, hab⟩

/-- The overlap test is exact: areas that do not overlap share no cell ... -/
theorem disjoint_of_overlaps_false {x y : Area} (h : x.overlaps y = false) :
    ∀ r c, ¬ (x.has r c ∧ y.has r c) := by
  intro r c hc
  match hc with
  | ⟨⟨h1, h2, h3, h4⟩, ⟨h5, h6, h7, h8⟩⟩ =>
      have hr := meet_of_common h1 h2 h5 h6
      have hcc := meet_of_common h3 h4 h7 h8
      unfold Area.overlaps at h
      rw [hr, hcc] at h
      exact Bool.noConfusion h

/-- ... and areas that overlap (each spanning at least one track) share one. -/
theorem shared_of_overlaps {x y : Area} (h1 : 1 ≤ x.rows) (h2 : 1 ≤ x.cols) (h3 : 1 ≤ y.rows)
    (h4 : 1 ≤ y.cols) (h : x.overlaps y = true) : ∃ r c, x.has r c ∧ y.has r c := by
  have h' := (PrintPdf.and_true_iff _ _).mp h
  match common_of_meet h1 h3 h'.1, common_of_meet h2 h4 h'.2 with
  | ⟨r, a1, a2, a3, a4⟩, ⟨c, b1, b2, b3, b4⟩ => exact ⟨r, c, ⟨a1, a2, b1, b2⟩, ⟨a3, a4, b3, b4⟩⟩

theorem clear_mem {x y : Area} : ∀ {P : List Area}, clear P x = true → y ∈ P → x.overlaps y = false
  | z :: r, h, hm => by
      have h' := (PrintPdf.and_true_iff _ _).mp h
      cases hm with
      | head _ =>
          cases ho : x.overlaps y with
          | false => rfl
          | true => rw [ho] at h'; exact Bool.noConfusion h'.1
      | tail _ hm' => exact clear_mem h'.2 hm'

theorem clear_intro {x : Area} : ∀ {P : List Area}, (∀ y, y ∈ P → x.overlaps y = false) →
    clear P x = true
  | [], _ => rfl
  | y :: r, h => by
      show (!(x.overlaps y) && clear r x) = true
      rw [h y (List.Mem.head r), clear_intro (fun z hz => h z (List.Mem.tail y hz))]
      rfl

/-- The last row line any area of the list reaches. -/
def rowEnd : List Area → Nat
  | [] => 0
  | y :: r => maxN (y.row + y.rows) (rowEnd r)

/-- The last column line any area of the list reaches. -/
def colEnd : List Area → Nat
  | [] => 0
  | y :: r => maxN (y.col + y.cols) (colEnd r)

theorem le_rowEnd {y : Area} : ∀ {P : List Area}, y ∈ P → y.row + y.rows ≤ rowEnd P
  | z :: r, hm => by
      cases hm with
      | head _ => exact le_maxN_left _ _
      | tail _ hm' => exact Nat.le_trans (le_rowEnd hm') (le_maxN_right _ _)

theorem le_colEnd {y : Area} : ∀ {P : List Area}, y ∈ P → y.col + y.cols ≤ colEnd P
  | z :: r, hm => by
      cases hm with
      | head _ => exact le_maxN_left _ _
      | tail _ hm' => exact Nat.le_trans (le_colEnd hm') (le_maxN_right _ _)

/-- Rows past every occupied cell are empty. -/
theorem clear_below {P : List Area} {r : Nat} (h : rowEnd P ≤ r) (m c n : Nat) :
    clear P ⟨r, m, c, n⟩ = true := by
  apply clear_intro
  intro y hy
  have hn : ¬ r < y.row + y.rows := Nat.not_lt_of_le (Nat.le_trans (le_rowEnd hy) h)
  show (meet r m y.row y.rows && meet c n y.col y.cols) = false
  unfold meet
  rw [decide_eq_false hn]
  rfl

/-- Columns past every occupied cell are empty. -/
theorem clear_right {P : List Area} {c : Nat} (h : colEnd P ≤ c) (r m n : Nat) :
    clear P ⟨r, m, c, n⟩ = true := by
  apply clear_intro
  intro y hy
  have hn : ¬ c < y.col + y.cols := Nat.not_lt_of_le (Nat.le_trans (le_colEnd hy) h)
  show (meet r m y.row y.rows && meet c n y.col y.cols) = false
  unfold meet
  rw [decide_eq_false hn]
  cases decide (r < y.row + y.rows) && decide (y.row < r + m) with
  | true => rfl
  | false => rfl

/-! #### Searching forward -/

/-- The first `k ≥ start` with `t k`, trying `fuel` values; `start + fuel` when none does. -/
def firstFrom (t : Nat → Bool) : Nat → Nat → Nat
  | 0, k => k
  | f + 1, k => if t k = true then k else firstFrom t f (k + 1)

theorem firstFrom_ge (t : Nat → Bool) : ∀ (f k : Nat), k ≤ firstFrom t f k
  | 0, _ => Nat.le_refl _
  | f + 1, k => by
      show k ≤ (if t k = true then k else firstFrom t f (k + 1))
      by_cases h : t k = true
      · rw [if_pos h]; exact Nat.le_refl k
      · rw [if_neg h]; exact Nat.le_trans (Nat.le_succ k) (firstFrom_ge t f (k + 1))

/-- Every value skipped fails the test. -/
theorem firstFrom_skip (t : Nat → Bool) : ∀ (f k j : Nat), k ≤ j → j < firstFrom t f k → t j = false
  | 0, k, j, h1, h2 => absurd h2 (Nat.not_lt_of_le h1)
  | f + 1, k, j, h1, h2 => by
      have e : firstFrom t (f + 1) k = if t k = true then k else firstFrom t f (k + 1) := rfl
      rw [e] at h2
      by_cases h : t k = true
      · rw [if_pos h] at h2; exact absurd h2 (Nat.not_lt_of_le h1)
      · rw [if_neg h] at h2
        cases Nat.eq_or_lt_of_le h1 with
        | inl hk =>
            rw [← hk]
            cases htk : t k with
            | false => rfl
            | true => exact absurd htk h
        | inr hk => exact firstFrom_skip t f (k + 1) j hk h2

/-- When some value up to `start + fuel` passes, the result passes. -/
theorem firstFrom_found (t : Nat → Bool) : ∀ (f k j : Nat), k ≤ j → j ≤ k + f → t j = true →
    t (firstFrom t f k) = true
  | 0, k, j, h1, h2, hj => by
      have e : j = k := Nat.le_antisymm h2 h1
      rw [e] at hj
      exact hj
  | f + 1, k, j, h1, h2, hj => by
      show t (if t k = true then k else firstFrom t f (k + 1)) = true
      by_cases h : t k = true
      · rw [if_pos h]; exact h
      · rw [if_neg h]
        apply firstFrom_found t f (k + 1) j _ (by rw [Nat.add_right_comm]; exact h2) hj
        cases Nat.eq_or_lt_of_le h1 with
        | inl hk => rw [← hk] at hj; exact absurd hj h
        | inr hk => exact hk


/-! #### Where one item goes -/

/-- `(r, c)` comes no earlier than `(r', c')` in row-major order. -/
def lexLe (a b : Nat × Nat) : Prop := a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 ≤ b.2)

/-- `(r, c)` comes strictly earlier in row-major order. -/
def lexLt (a b : Nat × Nat) : Prop := a.1 < b.1 ∨ (a.1 = b.1 ∧ a.2 < b.2)

theorem lexLe_trans {a b c : Nat × Nat} (h1 : lexLe a b) (h2 : lexLe b c) : lexLe a c := by
  cases h1 with
  | inl l1 =>
      cases h2 with
      | inl l2 => exact Or.inl (Nat.lt_trans l1 l2)
      | inr e2 => exact Or.inl (e2.1 ▸ l1)
  | inr e1 =>
      cases h2 with
      | inl l2 => exact Or.inl (e1.1 ▸ l2)
      | inr e2 => exact Or.inr ⟨e1.1.trans e2.1, Nat.le_trans e1.2 e2.2⟩

/-- The item, `m` rows by `n` columns, fits at row `r`, column `c`: inside the `C` columns of
    the implicit grid and clear of every occupied cell. -/
def fitAt (P : List Area) (m n C r c : Nat) : Bool := decide (c + n ≤ C) && clear P ⟨r, m, c, n⟩

/-- Where the search starts in row `r`: the cursor's column in the cursor's row `r0`, the
    start-most column line in every later row. -/
def rowFrom (r0 c0 r : Nat) : Nat := if r = r0 then c0 else 0

/-- 8.5 step 4, an item with an automatic position in both axes: "Increment the column position
    of the auto-placement cursor until either this item's grid area does not overlap any
    occupied grid cells, or the cursor's column position, plus the item's column span, overflow
    the number of columns in the implicit grid". A fitting column is below `C`, so `C` tries
    reach every candidate. -/
def colIn (P : List Area) (m n C r s : Nat) : Nat := firstFrom (fitAt P m n C r) C s

/-- Row `r` has room for the item from its starting column. -/
def rowOk (P : List Area) (m n C r0 c0 r : Nat) : Bool :=
  fitAt P m n C r (colIn P m n C r (rowFrom r0 c0 r))

/-- "Otherwise, increment the auto-placement cursor's row position (creating new rows in the
    implicit grid as necessary), set its column position to the start-most column line in the
    implicit grid, and return to the previous step." Rows past every occupied cell have room,
    so `rowEnd P + 1` tries reach one. -/
def autoRow (P : List Area) (m n C r0 c0 : Nat) : Nat :=
  firstFrom (rowOk P m n C r0 c0) (rowEnd P + 1) r0

/-- The item's row and column (`grid_cursor_step` drives the walk). -/
def autoSpot (P : List Area) (m n C r0 c0 : Nat) : Nat × Nat :=
  (autoRow P m n C r0 c0,
    colIn P m n C (autoRow P m n C r0 c0) (rowFrom r0 c0 (autoRow P m n C r0 c0)))

theorem fitAt_ok {P : List Area} {m n C r c : Nat} (h : fitAt P m n C r c = true) :
    c + n ≤ C ∧ clear P ⟨r, m, c, n⟩ = true := by
  have h' := (PrintPdf.and_true_iff _ _).mp h
  exact ⟨of_decide_eq_true h'.1, h'.2⟩

theorem colIn_found {P : List Area} {m n C r s j : Nat} (hs : s ≤ j) (hj : fitAt P m n C r j = true) :
    fitAt P m n C r (colIn P m n C r s) = true :=
  firstFrom_found _ C s j hs
    (Nat.le_trans (Nat.le_trans (Nat.le_add_right j n) (fitAt_ok hj).1) (Nat.le_add_left C s)) hj

theorem rowOk_of_fit {P : List Area} {m n C r0 c0 r j : Nat} (hs : rowFrom r0 c0 r ≤ j)
    (hj : fitAt P m n C r j = true) : rowOk P m n C r0 c0 r = true :=
  colIn_found hs hj

theorem autoRow_ok {P : List Area} {m n C : Nat} (r0 c0 : Nat) (hn : n ≤ C) :
    rowOk P m n C r0 c0 (autoRow P m n C r0 c0) = true := by
  apply firstFrom_found _ (rowEnd P + 1) r0 (r0 + (rowEnd P + 1)) (Nat.le_add_right _ _)
    (Nat.le_refl _)
  have hne : r0 + (rowEnd P + 1) ≠ r0 := by
    intro e
    have : r0 + (rowEnd P + 1) ≤ r0 + 0 := Nat.le_of_eq e
    exact Nat.not_succ_le_zero _ (Flex.le_of_add_le_add_left' r0 this)
  apply rowOk_of_fit (j := 0)
  · unfold rowFrom; rw [if_neg hne]; exact Nat.le_refl 0
  · show (decide (0 + n ≤ C) && clear P ⟨r0 + (rowEnd P + 1), m, 0, n⟩) = true
    rw [Nat.zero_add, decide_eq_true hn,
      clear_below (Nat.le_trans (Nat.le_succ _) (Nat.le_add_left _ _))]
    rfl

/-- The item fits where it is placed: inside the columns, clear of every occupied cell. -/
theorem autoSpot_fits (P : List Area) {m n C : Nat} (r0 c0 : Nat) (hn : n ≤ C) :
    fitAt P m n C (autoSpot P m n C r0 c0).1 (autoSpot P m n C r0 c0).2 = true :=
  autoRow_ok r0 c0 hn

/-- The cursor never moves backwards. -/
theorem autoSpot_after (P : List Area) (m n C r0 c0 : Nat) :
    lexLe (r0, c0) (autoSpot P m n C r0 c0) := by
  have hr := firstFrom_ge (rowOk P m n C r0 c0) (rowEnd P + 1) r0
  cases Nat.eq_or_lt_of_le hr with
  | inl e =>
      refine Or.inr ⟨e, ?_⟩
      show c0 ≤ colIn P m n C (autoRow P m n C r0 c0) (rowFrom r0 c0 (autoRow P m n C r0 c0))
      have e' : autoRow P m n C r0 c0 = r0 := e.symm
      rw [e']
      have hf : rowFrom r0 c0 r0 = c0 := by unfold rowFrom; rw [if_pos rfl]
      rw [hf]
      exact firstFrom_ge _ C c0
  | inr l => exact Or.inl l

/-- No earlier position from the cursor on fits: the item takes the first one in row-major
    order, as 8.5 step 4 walks it. -/
theorem autoSpot_first (P : List Area) (m n C r0 c0 : Nat) :
    ∀ r c, lexLe (r0, c0) (r, c) → lexLt (r, c) (autoSpot P m n C r0 c0) →
      fitAt P m n C r c = false := by
  intro r c hge hlt
  have hfrom : rowFrom r0 c0 r ≤ c := by
    unfold rowFrom
    by_cases e : r = r0
    · rw [if_pos e]
      cases hge with
      | inl l => rw [e] at l; exact absurd l (Nat.lt_irrefl _)
      | inr h => exact h.2
    · rw [if_neg e]; exact Nat.zero_le c
  have hr0 : r0 ≤ r := by
    cases hge with
    | inl l => exact Nat.le_of_lt l
    | inr h => exact Nat.le_of_eq h.1
  cases hf : fitAt P m n C r c with
  | false => rfl
  | true =>
      exfalso
      cases hlt with
      | inl l =>
          have hs := firstFrom_skip (rowOk P m n C r0 c0) (rowEnd P + 1) r0 r hr0 l
          rw [rowOk_of_fit hfrom hf] at hs
          exact Bool.noConfusion hs
      | inr h =>
          have h1 : r = autoRow P m n C r0 c0 := h.1
          have h2 : c < colIn P m n C (autoRow P m n C r0 c0)
              (rowFrom r0 c0 (autoRow P m n C r0 c0)) := h.2
          rw [← h1] at h2
          have hs := firstFrom_skip (fitAt P m n C r) C (rowFrom r0 c0 r) c hfrom h2
          rw [hf] at hs
          exact Bool.noConfusion hs

/-- 8.5 step 4, an item with a definite column (`cs`, span `n`) and an automatic row: "Set the
    column position of the cursor to the grid item's column-start line. If this is less than the
    previous column position of the cursor, increment the row position by 1." -/
def lockedStart (cs r c : Nat) : Nat := if cs < c then r + 1 else r

/-- "Increment the cursor's row position until a value is found where the grid item does not
    overlap any occupied grid cells (creating new rows in the implicit grid as necessary)." -/
def lockedRow (P : List Area) (m cs n r c : Nat) : Nat :=
  firstFrom (fun r' => clear P ⟨r', m, cs, n⟩) (rowEnd P) (lockedStart cs r c)

theorem lockedRow_clear (P : List Area) (m cs n r c : Nat) :
    clear P ⟨lockedRow P m cs n r c, m, cs, n⟩ = true :=
  firstFrom_found (fun r' => clear P ⟨r', m, cs, n⟩) (rowEnd P) _ _ (Nat.le_add_right _ _)
    (Nat.le_refl _) (clear_below (Nat.le_add_left _ _) m cs n)

theorem lockedRow_after (P : List Area) (m cs n r c : Nat) :
    lexLe (r, c) (lockedRow P m cs n r c, cs) := by
  have hge : lockedStart cs r c ≤ lockedRow P m cs n r c := firstFrom_ge _ _ _
  by_cases h : cs < c
  · have hs : lockedStart cs r c = r + 1 := by unfold lockedStart; rw [if_pos h]
    rw [hs] at hge
    exact Or.inl (Nat.lt_of_lt_of_le (Nat.lt_succ_self r) hge)
  · have hs : lockedStart cs r c = r := by unfold lockedStart; rw [if_neg h]
    rw [hs] at hge
    cases Nat.eq_or_lt_of_le hge with
    | inl e => exact Or.inr ⟨e, Nat.le_of_not_lt h⟩
    | inr l => exact Or.inl l

theorem lockedRow_first (P : List Area) (m cs n r c : Nat) :
    ∀ r', lockedStart cs r c ≤ r' → r' < lockedRow P m cs n r c → clear P ⟨r', m, cs, n⟩ = false :=
  fun r' h1 h2 => firstFrom_skip (fun r' => clear P ⟨r', m, cs, n⟩) (rowEnd P) _ r' h1 h2

/-- 8.5 step 2, an item with a definite row (`rs`, span `m`) and an automatic column: "Set the
    column-start line of its placement to the earliest (smallest positive index) line index that
    ensures this item's grid area will not overlap any occupied grid cells and that is past any
    grid items previously placed in this row by this step." `s` is the row's cursor. -/
def lockedCol (P : List Area) (rs m n s : Nat) : Nat :=
  firstFrom (fun c => clear P ⟨rs, m, c, n⟩) (colEnd P) s

theorem lockedCol_clear (P : List Area) (rs m n s : Nat) :
    clear P ⟨rs, m, lockedCol P rs m n s, n⟩ = true :=
  firstFrom_found (fun c => clear P ⟨rs, m, c, n⟩) (colEnd P) _ _ (Nat.le_add_right _ _)
    (Nat.le_refl _) (clear_right (Nat.le_add_left _ _) rs m n)

theorem lockedCol_after (P : List Area) (rs m n s : Nat) : s ≤ lockedCol P rs m n s :=
  firstFrom_ge _ _ _

theorem lockedCol_first (P : List Area) (rs m n s : Nat) :
    ∀ c, s ≤ c → c < lockedCol P rs m n s → clear P ⟨rs, m, c, n⟩ = false :=
  fun c h1 h2 => firstFrom_skip (fun c => clear P ⟨rs, m, c, n⟩) (colEnd P) s c h1 h2


/-! #### The algorithm (8.5 steps 1 to 4) -/

/-- A grid item after line resolution (`axisPlace`), in order-modified document order. -/
structure GItem where
  row : Place
  col : Place

/-- A placed item: its grid area, and whether auto-placement chose it. -/
structure Placed where
  area : Area
  auto : Bool

def areas (P : List Placed) : List Area := P.map Placed.area

/-- The area of an item with a definite position in both axes. -/
def explicitOf (it : GItem) : Option Area :=
  match it.row with
  | .auto _ => none
  | .fixed rs m =>
      match it.col with
      | .auto _ => none
      | .fixed cs n => some ⟨rs, m, cs, n⟩

/-- 8.5 step 1: "Position anything that's not auto-positioned." Placed lists are newest
    first. -/
def step1 : List GItem → List Placed → List Placed
  | [], P => P
  | it :: r, P =>
      match explicitOf it with
      | none => step1 r P
      | some a => step1 r (⟨a, false⟩ :: P)

/-- 8.5 step 2: "Process the items locked to a given row." `cur` holds, per row line, the
    column past the items this step placed with that row-start line (`lockedCol`). -/
def step2 : List GItem → List Placed → (Nat → Nat) → List Placed
  | [], P, _ => P
  | it :: r, P, cur =>
      match it.row with
      | .auto _ => step2 r P cur
      | .fixed rs m =>
          match it.col with
          | .fixed _ _ => step2 r P cur
          | .auto n =>
              step2 r (⟨⟨rs, m, lockedCol (areas P) rs m n (cur rs), n⟩, true⟩ :: P)
                (fun x => if x = rs then lockedCol (areas P) rs m n (cur rs) + n else cur x)

/-- The columns an item still to be placed in step 4 needs: its column end when its column is
    definite, its column span otherwise. -/
def colNeed (it : GItem) : Nat :=
  match it.row with
  | .fixed _ _ => 0
  | .auto _ =>
      match it.col with
      | .fixed cs n => cs + n
      | .auto n => n

def needCols : List GItem → Nat
  | [] => 0
  | it :: r => maxN (colNeed it) (needCols r)

/-- 8.5 step 3: "Determine the columns in the implicit grid": the explicit columns, the columns
    every item with a definite column position reaches, and the largest column span of an item
    without one. -/
def implicitCols (explicitCols : Nat) (items : List GItem) (P : List Placed) : Nat :=
  maxN explicitCols (maxN (colEnd (areas P)) (needCols items))

/-- 8.5 step 4: "Position the remaining grid items", the auto-placement cursor at `(cr, cc)`. -/
def step4 (C : Nat) : List GItem → List Placed → Nat → Nat → List Placed
  | [], P, _, _ => P
  | it :: r, P, cr, cc =>
      match it.row with
      | .fixed _ _ => step4 C r P cr cc
      | .auto m =>
          match it.col with
          | .fixed cs n =>
              step4 C r (⟨⟨lockedRow (areas P) m cs n cr cc, m, cs, n⟩, true⟩ :: P)
                (lockedRow (areas P) m cs n cr cc) cs
          | .auto n =>
              step4 C r
                (⟨⟨(autoSpot (areas P) m n C cr cc).1, m, (autoSpot (areas P) m n C cr cc).2, n⟩,
                  true⟩ :: P)
                (autoSpot (areas P) m n C cr cc).1 (autoSpot (areas P) m n C cr cc).2

/-- The items placed by steps 1 and 2. -/
def afterStep2 (items : List GItem) : List Placed := step2 items (step1 items []) (fun _ => 0)

/-- 8.5 with `grid-auto-flow: row` (sparse): every item's area, newest first; the cursor starts
    at the start-most row and column lines. -/
def placeRows (explicitCols : Nat) (items : List GItem) : List Placed :=
  step4 (implicitCols explicitCols items (afterStep2 items)) items (afterStep2 items) 0 0

/-! #### What is impossible: auto-placed items sharing a cell -/

/-- Newest first: an auto-placed item is clear of everything placed before it, and nothing
    explicit is placed after an auto-placed item. -/
def Good : List Placed → Prop
  | [] => True
  | x :: r => (x.auto = true → clear (areas r) x.area = true) ∧
      (x.auto = false → ∀ y, y ∈ r → y.auto = false) ∧ Good r

def AllExplicit (P : List Placed) : Prop := ∀ y, y ∈ P → y.auto = false

theorem step1_good : ∀ (items : List GItem) (P : List Placed), Good P → AllExplicit P →
    Good (step1 items P) ∧ AllExplicit (step1 items P)
  | [], _, hg, ha => ⟨hg, ha⟩
  | ⟨.auto _, _⟩ :: r, P, hg, ha => step1_good r P hg ha
  | ⟨.fixed _ _, .auto _⟩ :: r, P, hg, ha => step1_good r P hg ha
  | ⟨.fixed rs m, .fixed cs n⟩ :: r, P, hg, ha =>
      step1_good r (⟨⟨rs, m, cs, n⟩, false⟩ :: P)
        ⟨fun h => Bool.noConfusion h, fun _ => ha, hg⟩
        (fun y hy => by
          cases hy with
          | head _ => rfl
          | tail _ hm => exact ha y hm)

theorem step2_good : ∀ (items : List GItem) (P : List Placed) (cur : Nat → Nat), Good P →
    Good (step2 items P cur)
  | [], _, _, hg => hg
  | ⟨.auto _, _⟩ :: r, P, cur, hg => step2_good r P cur hg
  | ⟨.fixed _ _, .fixed _ _⟩ :: r, P, cur, hg => step2_good r P cur hg
  | ⟨.fixed rs m, .auto n⟩ :: r, P, cur, hg =>
      step2_good r _ _ ⟨fun _ => lockedCol_clear (areas P) rs m n (cur rs),
        fun h => Bool.noConfusion h, hg⟩

theorem mem_needCols {it : GItem} : ∀ {items : List GItem}, it ∈ items → colNeed it ≤ needCols items
  | _ :: r, hm => by
      cases hm with
      | head _ => exact le_maxN_left _ _
      | tail _ hm' => exact Nat.le_trans (mem_needCols hm') (le_maxN_right _ _)

theorem step4_good (C : Nat) : ∀ (items : List GItem) (P : List Placed) (cr cc : Nat),
    (∀ it, it ∈ items → colNeed it ≤ C) → Good P → Good (step4 C items P cr cc)
  | [], _, _, _, _, hg => hg
  | ⟨.fixed _ _, _⟩ :: r, P, cr, cc, hC, hg =>
      step4_good C r P cr cc (fun it h => hC it (List.Mem.tail _ h)) hg
  | ⟨.auto m, .fixed cs n⟩ :: r, P, cr, cc, hC, hg =>
      step4_good C r _ _ _ (fun it h => hC it (List.Mem.tail _ h))
        ⟨fun _ => lockedRow_clear (areas P) m cs n cr cc, fun h => Bool.noConfusion h, hg⟩
  | ⟨.auto m, .auto n⟩ :: r, P, cr, cc, hC, hg =>
      have hn : n ≤ C := hC ⟨.auto m, .auto n⟩ (List.Mem.head r)
      step4_good C r _ _ _ (fun it h => hC it (List.Mem.tail _ h))
        ⟨fun _ => (fitAt_ok (autoSpot_fits (areas P) cr cc hn)).2, fun h => Bool.noConfusion h,
          hg⟩

theorem needCols_le (explicitCols : Nat) (items : List GItem) (P : List Placed) :
    ∀ it, it ∈ items → colNeed it ≤ implicitCols explicitCols items P :=
  fun _ h => Nat.le_trans (mem_needCols h)
    (Nat.le_trans (le_maxN_right _ _) (le_maxN_right _ _))

theorem placeRows_good (explicitCols : Nat) (items : List GItem) :
    Good (placeRows explicitCols items) := by
  apply step4_good _ items _ 0 0 (needCols_le explicitCols items _)
  apply step2_good
  exact (step1_good items [] True.intro (fun _ h => nomatch h)).1

theorem good_pairwise : ∀ {P : List Placed}, Good P →
    List.Pairwise (fun x y => (x.auto = true ∨ y.auto = true) →
      ∀ r c, ¬ (x.area.has r c ∧ y.area.has r c)) P
  | [], _ => List.Pairwise.nil
  | x :: r, ⟨h1, h2, h3⟩ => by
      apply List.Pairwise.cons _ (good_pairwise h3)
      intro y hy hor
      cases hx : x.auto with
      | true =>
          exact disjoint_of_overlaps_false
            (clear_mem (h1 hx) (Flex.mem_map_of_mem Placed.area hy))
      | false =>
          have hyf := h2 hx y hy
          rw [hx, hyf] at hor
          cases hor with
          | inl h => exact Bool.noConfusion h
          | inr h => exact Bool.noConfusion h

/-- 8.5, row flow, sparse: an item that auto-placement positions never shares a cell with any
    other item, explicit or auto-placed. (Explicitly placed items may overlap each other: the
    author put them there.) -/
theorem placement_no_shared_cell (explicitCols : Nat) (items : List GItem) :
    List.Pairwise (fun x y => (x.auto = true ∨ y.auto = true) →
      ∀ r c, ¬ (x.area.has r c ∧ y.area.has r c)) (placeRows explicitCols items) :=
  good_pairwise (placeRows_good explicitCols items)


/-! #### What is impossible: areas outside the implicit grid's columns -/

/-- Every placed area lies within the columns of the implicit grid. -/
def InCols (C : Nat) (P : List Placed) : Prop := ∀ x, x ∈ P → x.area.col + x.area.cols ≤ C

theorem step4_cols (C : Nat) : ∀ (items : List GItem) (P : List Placed) (cr cc : Nat),
    (∀ it, it ∈ items → colNeed it ≤ C) → InCols C P → InCols C (step4 C items P cr cc)
  | [], _, _, _, _, h => h
  | ⟨.fixed _ _, _⟩ :: r, P, cr, cc, hC, h =>
      step4_cols C r P cr cc (fun it hm => hC it (List.Mem.tail _ hm)) h
  | ⟨.auto m, .fixed cs n⟩ :: r, P, cr, cc, hC, h =>
      step4_cols C r _ _ _ (fun it hm => hC it (List.Mem.tail _ hm)) (fun x hx => by
        cases hx with
        | head _ => exact hC ⟨.auto m, .fixed cs n⟩ (List.Mem.head r)
        | tail _ hm => exact h x hm)
  | ⟨.auto m, .auto n⟩ :: r, P, cr, cc, hC, h =>
      have hn : n ≤ C := hC ⟨.auto m, .auto n⟩ (List.Mem.head r)
      step4_cols C r _ _ _ (fun it hm => hC it (List.Mem.tail _ hm)) (fun x hx => by
        cases hx with
        | head _ => exact (fitAt_ok (autoSpot_fits (areas P) cr cc hn)).1
        | tail _ hm => exact h x hm)

/-- 8.5 step 3 sizes the implicit grid so that every area fits in its columns. -/
theorem placement_within_columns (explicitCols : Nat) (items : List GItem) :
    InCols (implicitCols explicitCols items (afterStep2 items)) (placeRows explicitCols items) := by
  apply step4_cols _ items _ 0 0 (needCols_le explicitCols items _)
  intro x hx
  exact Nat.le_trans (le_colEnd (Flex.mem_map_of_mem Placed.area hx))
    (Nat.le_trans (le_maxN_left _ _) (le_maxN_right _ _))

/-! #### What is impossible: the cursor moving backwards -/

/-- `L` is `P` followed by placements whose start positions (each the auto-placement cursor
    right after placing it) never decrease in row-major order, starting at `start`. -/
inductive Steps (P : List Placed) (start : Nat × Nat) : Nat × Nat → List Placed → Prop
  | base : Steps P start start P
  | step {cur : Nat × Nat} {L : List Placed} (x : Placed) :
      Steps P start cur L → lexLe cur (x.area.row, x.area.col) →
      Steps P start (x.area.row, x.area.col) (x :: L)

theorem step4_steps (C : Nat) (P0 : List Placed) (start : Nat × Nat) :
    ∀ (items : List GItem) (P : List Placed) (cr cc : Nat), Steps P0 start (cr, cc) P →
      ∃ cur, Steps P0 start cur (step4 C items P cr cc)
  | [], _, cr, cc, h => ⟨(cr, cc), h⟩
  | ⟨.fixed _ _, _⟩ :: r, P, cr, cc, h => step4_steps C P0 start r P cr cc h
  | ⟨.auto m, .fixed cs n⟩ :: r, P, cr, cc, h =>
      step4_steps C P0 start r _ _ _
        (Steps.step ⟨⟨lockedRow (areas P) m cs n cr cc, m, cs, n⟩, true⟩ h
          (lockedRow_after (areas P) m cs n cr cc))
  | ⟨.auto m, .auto n⟩ :: r, P, cr, cc, h =>
      step4_steps C P0 start r _ _ _
        (Steps.step ⟨⟨(autoSpot (areas P) m n C cr cc).1, m, (autoSpot (areas P) m n C cr cc).2, n⟩,
          true⟩ h (autoSpot_after (areas P) m n C cr cc))

/-- 8.5, sparse: the auto-placement cursor never moves backwards. Step 4's placements, in
    order, start at row-major positions that never decrease, from the start-most row and
    column. -/
theorem placement_cursor_monotone (explicitCols : Nat) (items : List GItem) :
    ∃ cur, Steps (afterStep2 items) (0, 0) cur (placeRows explicitCols items) :=
  step4_steps _ _ _ items _ 0 0 Steps.base

/-! #### Every item is placed once -/

/-- The step of 8.5 that places an item: `0` both axes definite, `1` locked to a row, `2` the
    rest. -/
def phase (it : GItem) : Nat :=
  match it.row with
  | .auto _ => 2
  | .fixed _ _ =>
      match it.col with
      | .fixed _ _ => 0
      | .auto _ => 1

def inPhase (k : Nat) (it : GItem) : Nat := if phase it = k then 1 else 0

theorem step1_length : ∀ (items : List GItem) (P : List Placed),
    (step1 items P).length = P.length + Flex.sumBy (inPhase 0) items
  | [], P => rfl
  | ⟨.auto m, col⟩ :: r, P => by
      show (step1 r P).length = P.length + (0 + Flex.sumBy (inPhase 0) r)
      rw [Nat.zero_add]; exact step1_length r P
  | ⟨.fixed rs m, .auto n⟩ :: r, P => by
      show (step1 r P).length = P.length + (0 + Flex.sumBy (inPhase 0) r)
      rw [Nat.zero_add]; exact step1_length r P
  | ⟨.fixed rs m, .fixed cs n⟩ :: r, P => by
      show (step1 r (⟨⟨rs, m, cs, n⟩, false⟩ :: P)).length = P.length + (1 + Flex.sumBy (inPhase 0) r)
      rw [step1_length r, ← Nat.add_assoc]
      rfl

theorem step2_length : ∀ (items : List GItem) (P : List Placed) (cur : Nat → Nat),
    (step2 items P cur).length = P.length + Flex.sumBy (inPhase 1) items
  | [], P, _ => rfl
  | ⟨.auto m, col⟩ :: r, P, cur => by
      show (step2 r P cur).length = P.length + (0 + Flex.sumBy (inPhase 1) r)
      rw [Nat.zero_add]; exact step2_length r P cur
  | ⟨.fixed rs m, .fixed cs n⟩ :: r, P, cur => by
      show (step2 r P cur).length = P.length + (0 + Flex.sumBy (inPhase 1) r)
      rw [Nat.zero_add]; exact step2_length r P cur
  | ⟨.fixed rs m, .auto n⟩ :: r, P, cur => by
      show (step2 r (_ :: P) _).length = P.length + (1 + Flex.sumBy (inPhase 1) r)
      rw [step2_length r, ← Nat.add_assoc]
      rfl

theorem step4_length (C : Nat) : ∀ (items : List GItem) (P : List Placed) (cr cc : Nat),
    (step4 C items P cr cc).length = P.length + Flex.sumBy (inPhase 2) items
  | [], P, _, _ => rfl
  | ⟨.fixed rs m, .fixed cs n⟩ :: r, P, cr, cc => by
      show (step4 C r P cr cc).length = P.length + (0 + Flex.sumBy (inPhase 2) r)
      rw [Nat.zero_add]; exact step4_length C r P cr cc
  | ⟨.fixed rs m, .auto n⟩ :: r, P, cr, cc => by
      show (step4 C r P cr cc).length = P.length + (0 + Flex.sumBy (inPhase 2) r)
      rw [Nat.zero_add]; exact step4_length C r P cr cc
  | ⟨.auto m, .fixed cs n⟩ :: r, P, cr, cc => by
      show (step4 C r (_ :: P) _ _).length = P.length + (1 + Flex.sumBy (inPhase 2) r)
      rw [step4_length C r, ← Nat.add_assoc]
      rfl
  | ⟨.auto m, .auto n⟩ :: r, P, cr, cc => by
      show (step4 C r (_ :: P) _ _).length = P.length + (1 + Flex.sumBy (inPhase 2) r)
      rw [step4_length C r, ← Nat.add_assoc]
      rfl

theorem phases_one : ∀ it : GItem, inPhase 0 it + inPhase 1 it + inPhase 2 it = 1
  | ⟨.auto _, _⟩ => rfl
  | ⟨.fixed _ _, .auto _⟩ => rfl
  | ⟨.fixed _ _, .fixed _ _⟩ => rfl

theorem sumBy_one {α : Type} : ∀ l : List α, Flex.sumBy (fun _ => 1) l = l.length
  | [] => rfl
  | _ :: r => by
      show 1 + Flex.sumBy (fun _ => 1) r = r.length + 1
      rw [sumBy_one r, Nat.add_comm]

/-- 8.5 places every item exactly once: one area per item. -/
theorem placement_count (explicitCols : Nat) (items : List GItem) :
    (placeRows explicitCols items).length = items.length := by
  show (step4 _ items (afterStep2 items) 0 0).length = items.length
  rw [step4_length]
  show (step2 items (step1 items []) (fun _ => 0)).length + _ = _
  rw [step2_length, step1_length]
  show 0 + _ + _ + _ = _
  rw [Nat.zero_add, ← Flex.sumBy_add, ← Flex.sumBy_add, ← sumBy_one items]
  exact Flex.sumBy_eq_mem (fun it _ => phases_one it)

/-! #### Column flow -/

def Area.swap (a : Area) : Area := ⟨a.col, a.cols, a.row, a.rows⟩

def GItem.swap (it : GItem) : GItem := ⟨it.col, it.row⟩

/-- 8.5 with `grid-auto-flow: column`: row flow with rows and columns exchanged
    ("in the column auto-placement direction, swap rows and columns"). -/
def placeCols (explicitRows : Nat) (items : List GItem) : List Placed :=
  (placeRows explicitRows (items.map GItem.swap)).map (fun x => ⟨x.area.swap, x.auto⟩)

theorem has_swap {a : Area} {r c : Nat} (h : a.swap.has r c) : a.has c r :=
  match h with
  | ⟨h1, h2, h3, h4⟩ => ⟨h3, h4, h1, h2⟩

theorem pairwise_map {α β : Type} (f : α → β) {R : β → β → Prop} :
    ∀ {l : List α}, List.Pairwise (fun a b => R (f a) (f b)) l → List.Pairwise R (l.map f)
  | [], _ => List.Pairwise.nil
  | a :: r, List.Pairwise.cons h hr => by
      apply List.Pairwise.cons _ (pairwise_map f hr)
      intro y hy
      match Flex.exists_of_mem_map f hy with
      | ⟨b, hb, he⟩ => rw [← he]; exact h b hb

/-- Column flow keeps the guarantee: an auto-placed item shares no cell with any other. -/
theorem placement_no_shared_cell_cols (explicitRows : Nat) (items : List GItem) :
    List.Pairwise (fun x y => (x.auto = true ∨ y.auto = true) →
      ∀ r c, ¬ (x.area.has r c ∧ y.area.has r c)) (placeCols explicitRows items) := by
  apply pairwise_map
  apply List.Pairwise.imp _ (placement_no_shared_cell explicitRows (items.map GItem.swap))
  intro x y h hor r c hc
  exact h hor c r ⟨has_swap hc.1, has_swap hc.2⟩


/-! ### Self-alignment (CSS Box Alignment 3 sections 4.4, 6.1 to 6.3; CSS Grid 11) -/

/-- Codes of the `justify-self`/`align-self`/`justify-items`/`align-items` keywords, after
    mapping the direction-relative ones for a left-to-right, top-to-bottom grid (`left`,
    `self-start`, `flex-start` and, as a reading, `baseline` are `start`; `right`, `self-end`,
    `flex-end` are `end`; `legacy` is `normal`): `0` auto (self only), `1` normal, `2` stretch,
    `3` start, `4` end, `5` center. -/
def alignNormal : Nat := 1

/-- `auto` in `*-self` takes the container's `*-items` value (Box Alignment 6.1, 6.2); a
    container value of `auto` (invalid there) reads as `normal`. -/
def selfMode (self items : Nat) : Nat := if self = 0 then (if items = 0 then 1 else items) else self

/-- Whether the item is stretched to its area (Box Alignment 6.1 and CSS Grid 6.6): its size in
    the axis is `auto` and the mode is `stretch`, or `normal` on an item without a preferred
    aspect ratio (`normal` "behaves as `start`" on one with a ratio). -/
def stretches (mode : Nat) (autoSize ratio : Bool) : Bool :=
  autoSize && (decide (mode = 2) || (decide (mode = 1) && !ratio))

/-- The item's used size in the axis: a stretched item takes its area's size (less its margins,
    `area`), clamped by its min and max sizes (`Flex.clampSize`, the min winning); any other
    keeps its size. -/
def alignSize (mode : Nat) (autoSize ratio : Bool) (area size lo : Nat) (hi : Option Nat) : Nat :=
  if stretches mode autoSize ratio = true then Flex.clampSize lo hi area else size

/-- The item's offset from its area's start (after its start margin), as a sign (`true`:
    before the start) and a magnitude: zero for `start`, `stretch` and `normal`; the free space
    `area - size` for `end`; half of it, rounded toward zero (Chromium `LayoutUnit` division),
    for `center`. Overflow alignment defaults to unsafe, so an overflowing item may start before
    its area; `safe` (Box Alignment 4.4) aligns an overflowing item as `start`. -/
def alignOffset (mode : Nat) (safe : Bool) (area size : Nat) : Bool × Nat :=
  if (safe && decide (area < size)) = true then (false, 0)
  else if mode = 4 then (decide (area < size), Flex.absDiff area size)
  else if mode = 5 then (decide (area < size), Flex.absDiff area size / 2)
  else (false, 0)

theorem selfMode_auto (items : Nat) (h : items ≠ 0) : selfMode 0 items = items := by
  unfold selfMode; rw [if_pos rfl, if_neg h]

theorem selfMode_own {self : Nat} (h : self ≠ 0) (items : Nat) : selfMode self items = self := by
  unfold selfMode; rw [if_neg h]

/-- A definite size is never stretched. -/
theorem no_stretch_definite (mode : Nat) (ratio : Bool) : stretches mode false ratio = false := rfl

theorem stretch_fills_area {mode : Nat} {ratio : Bool} {area size lo : Nat}
    (h : stretches mode true ratio = true) (hlo : lo ≤ area) :
    alignSize mode true ratio area size lo none = area := by
  unfold alignSize; rw [if_pos h]; exact Flex.clamp_id hlo

theorem align_start (safe : Bool) (area size : Nat) : alignOffset 3 safe area size = (false, 0) := by
  unfold alignOffset
  cases (safe && decide (area < size)) with
  | true => rfl
  | false => rfl

/-- `end`: an item that fits ends flush with its area. -/
theorem align_end_flush (safe : Bool) {area size : Nat} (h : size ≤ area) :
    alignOffset 4 safe area size = (false, area - size) ∧ (area - size) + size = area := by
  have hn : decide (area < size) = false := decide_eq_false (Nat.not_lt_of_le h)
  unfold alignOffset
  rw [hn, Bool.and_false, if_neg (fun e => Bool.noConfusion e), if_pos rfl,
    Flex.absDiff_of_le h]
  exact ⟨rfl, Arith.sub_add_cancel area size h⟩

/-- `center`: an item that fits sits in the middle of its area, to within one unit. -/
theorem align_center_bounds (safe : Bool) {area size : Nat} (h : size ≤ area) :
    alignOffset 5 safe area size = (false, (area - size) / 2) ∧
      (area - size) / 2 * 2 ≤ area - size ∧ area - size < (area - size) / 2 * 2 + 2 := by
  have hn : decide (area < size) = false := decide_eq_false (Nat.not_lt_of_le h)
  unfold alignOffset
  rw [hn, Bool.and_false, if_neg (fun e => Bool.noConfusion e), if_neg (fun e => Nat.noConfusion
    (Nat.succ.inj (Nat.succ.inj (Nat.succ.inj (Nat.succ.inj e))))), if_pos rfl,
    Flex.absDiff_of_le h]
  refine ⟨rfl, Flex.div_mul_le' _ 2 (by decide), ?_⟩
  have hl := Flex.lt_div_succ_mul (area - size) 2 (by decide)
  rw [Nat.succ_mul] at hl
  exact hl

/-- An item that fits its area stays inside it, whatever the mode. -/
theorem align_inside (mode : Nat) (safe : Bool) {area size : Nat} (h : size ≤ area) :
    (alignOffset mode safe area size).1 = false ∧
      (alignOffset mode safe area size).2 + size ≤ area := by
  have hn : decide (area < size) = false := decide_eq_false (Nat.not_lt_of_le h)
  have hd : Flex.absDiff area size = area - size := Flex.absDiff_of_le h
  unfold alignOffset
  rw [hn, Bool.and_false, if_neg (fun e => Bool.noConfusion e)]
  by_cases h4 : mode = 4
  · rw [if_pos h4, hd]
    exact ⟨rfl, Nat.le_of_eq (Arith.sub_add_cancel area size h)⟩
  · rw [if_neg h4]
    by_cases h5 : mode = 5
    · rw [if_pos h5, hd]
      refine ⟨rfl, ?_⟩
      have hle : (area - size) / 2 ≤ area - size :=
        Flex.div_le_of_lt_mul (by decide) (by
          rw [Flex.add_mul', Nat.one_mul]
          exact Nat.lt_of_le_of_lt (by rw [Nat.mul_two]; exact Nat.le_add_right _ _)
            (Nat.lt_add_of_pos_right (by decide)))
      exact Nat.le_trans (Nat.add_le_add_right hle size)
        (Nat.le_of_eq (Arith.sub_add_cancel area size h))
    · rw [if_neg h5]
      exact ⟨rfl, by rw [Nat.zero_add]; exact h⟩

/-- Unsafe `end` with an overflowing item: the item still ends flush with its area, starting
    `size - area` before it. -/
theorem align_end_overflow {area size : Nat} (h : area < size) :
    alignOffset 4 false area size = (true, size - area) := by
  unfold alignOffset
  rw [decide_eq_true h, Bool.false_and, if_neg (fun e => Bool.noConfusion e), if_pos rfl,
    Flex.absDiff_of_ge (Nat.le_of_lt h)]

/-- `safe` never lets an overflowing item start before its area. -/
theorem align_safe_overflow (mode : Nat) {area size : Nat} (h : area < size) :
    alignOffset mode true area size = (false, 0) := by
  unfold alignOffset
  rw [decide_eq_true h]
  rfl

/-! ### Examples (units of 1/64 px; factors in millionths) -/

theorem grid_examples :
    -- `1fr 2fr` in 600px.
    expandFlex 38400 0 [⟨0, 1000000, true⟩, ⟨0, 2000000, true⟩] = [12800, 25600] ∧
    -- `repeat(3, 1fr)` with a 10px gap in 600px: (600 - 20) / 3, cumulative-rounded.
    expandFlex 38400 1280 [⟨0, 1000000, true⟩, ⟨0, 1000000, true⟩, ⟨0, 1000000, true⟩] =
      [12373, 12374, 12373] ∧
    -- `minmax(500px, 2fr) 0.5fr` in 600px: the first track is inflexible (2 * 240 < 500), and
    -- the flex factor sum left (0.5) is below one, so the second takes half of the 100px left.
    expandFlex 38400 0 [⟨32000, 2000000, true⟩, ⟨0, 500000, true⟩] = [32000, 3200] ∧
    -- `100px 1fr` in 600px.
    expandFlex 38400 0 [⟨6400, 0, false⟩, ⟨0, 1000000, true⟩] = [6400, 32000] ∧
    -- `repeat(auto-fill, 100px)` with a 10px gap in 600px: five tracks.
    autoRepeat 38400 640 0 7040 = 5 ∧
    -- Three columns, five auto-placed 1x1 items (newest first).
    (placeRows 3 [⟨.auto 1, .auto 1⟩, ⟨.auto 1, .auto 1⟩, ⟨.auto 1, .auto 1⟩, ⟨.auto 1, .auto 1⟩,
      ⟨.auto 1, .auto 1⟩]).map (fun x => (x.area.row, x.area.col)) =
      [(1, 1), (1, 0), (0, 2), (0, 1), (0, 0)] ∧
    -- Three columns: a 1x1, then two column-span-2 items; the second wraps to the next row.
    (placeRows 3 [⟨.auto 1, .auto 1⟩, ⟨.auto 1, .auto 2⟩, ⟨.auto 1, .auto 2⟩]).map
      (fun x => (x.area.row, x.area.col)) = [(1, 0), (0, 1), (0, 0)] ∧
    -- An item placed at row 1, column 2 explicitly; two auto items flow around it.
    (placeRows 3 [⟨.fixed 0 1, .fixed 1 1⟩, ⟨.auto 1, .auto 1⟩, ⟨.auto 1, .auto 1⟩]).map
      (fun x => (x.area.row, x.area.col)) = [(0, 2), (0, 0), (0, 1)] ∧
    -- `grid-column: 1` after an auto item: column 1 of row 1 is taken, so it goes to row 2.
    (placeRows 3 [⟨.auto 1, .auto 1⟩, ⟨.auto 1, .fixed 0 1⟩]).map
      (fun x => (x.area.row, x.area.col)) = [(1, 0), (0, 0)] ∧
    -- `center` of a 50px item in a 100px area.
    alignOffset 5 false 6400 3200 = (false, 1600) := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩


/-! ### The kernels' field functions -/

/-- `grid_fr_leftover`: a difference floored at zero. -/
def leftoverOf (space used : Nat) : Nat := space - used

theorem leftover_of (space fixed : Nat) (ss : List FrSlot) :
    leftover space fixed ss = leftoverOf space (fixed + Flex.sumBy FrSlot.fixedPart ss) := rfl

/-- `grid_fr_violates`. -/
def violatesOf (L T base flex : Nat) (frozen : Bool) : Bool := !frozen && decide (L * flex < base * T)

theorem violates_of (L T : Nat) (s : FrSlot) : violates L T s = violatesOf L T s.base s.flex s.frozen :=
  rfl

/-- `grid_fr_size`: an inflexible track keeps its base size, a flexible one takes the larger of
    its base size and its share. -/
def frSizeOf (frozen : Bool) (base share : Nat) : Nat := if frozen then base else maxN base share

theorem frShares_cons (L T P : Nat) (s : FrSlot) (r : List FrSlot) :
    frShares L T P (s :: r) =
      frSizeOf s.frozen s.base (Flex.shareOf L P s.flex T) :: frShares L T (P + s.flexPart) r := rfl

/-- `grid_next_start`. -/
def nextStart (start size gap : Nat) : Nat := start + size + gap

theorem starts_cons (g o x : Nat) (r : List Nat) :
    starts g o (x :: r) = o :: starts g (nextStart o x g) r := rfl

/-- `grid_span_size`. -/
def spanSizeOf (sum n gap : Nat) : Nat := sum + (n - 1) * gap

theorem spanSize_of (g : Nat) (l : List Nat) (a n : Nat) :
    spanSize g l a n = spanSizeOf (Flex.sumBy id ((l.drop a).take n)) n g := rfl

/-- `grid_fits`. -/
def fitsCols (c n C : Nat) : Bool := decide (c + n ≤ C)

theorem fitAt_of (P : List Area) (m n C r c : Nat) :
    fitAt P m n C r c = (fitsCols c n C && clear P ⟨r, m, c, n⟩) := rfl

/-- The flex grow share a 12.8 `auto` track takes is `flex_share`'s with weight one. -/
theorem stretch_share (free k i : Nat) (h : i + 1 ≤ k) :
    Flex.shareFields free i 1 k = (true, Flex.shareOf free i 1 k) :=
  Flex.share_fields_ok h

end Grid

/-! ## Floats: placement, clearance, line boxes beside floats, BFC heights (CSS 2.1 9.5) (G1)

`src/layout*` has no floats: `float` and `clear` are not parsed, a floated element is laid out
in normal flow (a block box below the previous one, an inline box on the current line), line
boxes always span the full content width, and a block's auto height is the sum of its in-flow
children whatever its `overflow` or `display: flow-root`. This section states, before any
implementation, what the float code must compute in integer layout units, and as theorems what
must never happen: a float whose outer edge on its side is outside its containing block, a
float overlapping an earlier float in its band, a float above an earlier float or above the line
or block before it, a float above a float it clears, a float placed lower or farther from its
side than the rules allow, a float sticking out of its containing block beside another float, a
line box overlapping a float beside it or wider than its containing block, a negative available
width, a block with `clear` above a float it clears, a BFC root shorter than its floats, a
non-root block made taller by floats.

Sources, each read as the rule it states (CSS 2.1, REC 2011-06-07):
* 9.5.1, rules 1 to 9: "1. The left outer edge of a left-floating box may not be to the left of
  the left edge of its containing block. An analogous rule holds for right-floating elements.
  2. If the current box is left-floating, and there are any left-floating boxes generated by
  elements earlier in the source document, then for each such earlier box, either the left outer
  edge of the current box must be to the right of the right outer edge of the earlier box, or its
  top must be lower than the bottom of the earlier box. Analogous rules hold for right-floating
  boxes. 3. The right outer edge of a left-floating box may not be to the right of the left outer
  edge of any right-floating box that is next to it. Analogous rules hold for right-floating
  elements. 4. A floating box's outer top may not be higher than the top of its containing
  block. ... 5. The outer top of a floating box may not be higher than the outer top of any block
  or floated box generated by an element earlier in the source document. 6. The outer top of an
  element's floating box may not be higher than the top of any line-box containing a box
  generated by an element earlier in the source document. 7. A left-floating box that has
  another left-floating box to its left may not have its right outer edge to the right of its
  containing block's right edge. ... 8. A floating box must be placed as high as possible.
  9. A left-floating box must be put as far to the left as possible, a right-floating box as far
  to the right as possible. A higher position is preferred over one that is further to the
  left/right."
* 9.5: "a line box next to a float is shortened to make room for the margin box of the float.
  If a shortened line box is too small to contain any content, then the line box is shifted
  downward (and its width recomputed) until either some content fits or there are no more floats
  present"; a float met on a line is "shifted to the left or right on the current line".
* 9.5.2 (`clear`, "Applies to: block-level elements"): for a block, clearance places "the border
  edge of the block even with the bottom outer edge of the lowest float that is to be cleared",
  unless its hypothetical position is already lower; for a float, rule 10: "the top outer edge
  of the float must be below the bottom outer edge of all earlier left-floating boxes (in the
  case of 'clear: left'), or all earlier right-floating boxes (in the case of 'clear: right'), or
  both ('clear: both')".
* 9.4.1: "Floats, absolutely positioned elements, block containers (such as inline-blocks,
  table-cells, and table-captions) that are not block boxes, and block boxes with 'overflow'
  other than 'visible' (except when that value has been propagated to the viewport) establish
  new block formatting contexts"; CSS Display 3: `display: flow-root`; flex and grid items
  (CSS Flexbox 4, CSS Grid 6) establish independent formatting contexts.
* 9.7: "if 'position' has the value 'absolute' or 'fixed', the box is absolutely positioned, the
  computed value of 'float' is 'none'"; with `display: none`, "'position' and 'float' do not
  apply"; a float is block-level.
* 10.3.5: a float with `width: auto` takes "min(max(preferred minimum width, available width),
  preferred width)".
* 10.6.3: for a block whose height is `auto`, "Only children in the normal flow are taken into
  account (i.e., floating boxes and absolutely positioned boxes are ignored ...)"; 10.6.7: for a
  BFC root, "if the element has any floating descendants whose bottom margin edge is below the
  element's bottom content edge, then the height is increased to include those edges. Only
  floats that participate in this block formatting context are taken into account".
* Chromium `LayoutUnit`: lengths in 1/64 px.

Deliberate readings:
* Geometry is in the coordinates of the block formatting context (BFC) the floats participate
  in, so floats of one block shorten the lines of later blocks of the same BFC. A float is its
  margin box (`Fl`); horizontal positions are insets from the BFC's content edge on the float's
  own side, so a right float wider than its room overflows to the left (`xOf`) and every
  quantity is a natural number. Negative margins are not specified here (production clamps an
  outer size at zero).
* "Lower than the bottom" (rule 2) and "next to" (rule 3) are read with touching edges not
  overlapping: an earlier float is in the band `[y, y + h)` of a box when their vertical extents
  overlap, or, for a box of height zero, when it spans `y` (`meetsF`). Because of rule 5 every
  earlier float starts at or above a float's top, so this is exactly "its top is above the
  earlier box's bottom" (`place_rule_2_3`).
* Rules 2, 3 and 7 together are `bandOk`: a band with no float in it takes any float, which then
  sits against its containing block's edge even if it is too wide (rule 7 binds only with a float
  "to its left"; any float in the band, inside the containing block or not, binds). A band with a
  float in it takes the float when it fits between the band's edges. The same test, with the
  width of the first unbreakable content, decides where a line box goes (9.5).
* Rule 8 is a search down from the start (`startOf`: rules 4 to 6 as `y0`, rule 5 as the highest
  earlier float top, 9.5.2 rule 10 as `clearY`) through the float bottoms, at most one move per
  float (`findY_ok`); no band it passes takes the box (`findY_highest`), and no band strictly
  between two float bottoms differs from the band at the upper one (`bandOk_below`).
* A float met inside a line goes at that line box's top when the line is still empty or it fits
  beside the content already on the line, else at the line box's bottom (Chromium LayoutNG).
* Clearance on a block is `clearTop`: the greater of its hypothetical top border edge and the
  lowest bottom it clears; its interaction with margin collapsing (9.5.2 "clearance can be
  negative") is not specified here.
* Not specified here: the border box of a BFC root next to floats (9.5, "must not overlap the
  margin box of any floats"), `shape-outside`, and the vertical alignment of floats inside
  inline content beyond the line box's top.

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production calls;
`MoliProofs.lean` proves each equal to its field function here. The loops over the floats of a BFC
stay in Rust and are exactly the recursions `edgeOf`, `anyMeets`, `lowerOf`, `clearY`, `topMax`,
`bottomMax` and `findY` below (`findY_succ`, `edgeOf_cons`, `lowerOf_cons`, `clearY_cons`). Lengths
are `u64` units of at most `Flex.freeCap`, so every three-term sum fits `u64` (`sum3_fits_u64`);
codes are `u8`.
* `float_meets(y: u64, h: u64, top: u64, bottom: u64) -> bool` is `meetsF`.
* `float_on_side(left: bool, float_left: bool) -> bool` is `onSide`.
* `float_edge(sel: bool, meets: bool, acc: u64, inset: u64, w: u64) -> u64` is `edgeStep`.
* `float_side_base(left: bool, a: u64, b: u64) -> u64` is `sideBase`.
* `float_fits(l: u64, need: u64, r: u64, bfc_w: u64) -> bool` is `fitsF`.
* `float_band_ok(any: bool, fits: bool) -> bool` is `okF`.
* `float_lower(has: bool, acc: u64, meets: bool, bottom: u64) -> (bool, u64)` is `lowerStep`.
* `float_clears(code: u8, left: bool) -> bool` is `clears`.
* `float_clear_step(code: u8, left: bool, acc: u64, bottom: u64) -> u64` is `clearStep`.
* `float_max(a: u64, b: u64) -> u64` is `Grid.maxN` (`topMax`, `bottomMax`, `clearTop`).
* `float_start(y0: u64, top_max: u64, clear_y: u64) -> u64` is `startOf`.
* `float_avail(bfc_w: u64, l: u64, r: u64) -> u64` is `availOf`.
* `float_x(left: bool, bfc_w: u64, inset: u64, w: u64) -> (bool, u64)` is `xOf`.
* `float_line_top(empty: bool, used: u64, avail: u64, w: u64, top: u64, bottom: u64) -> u64` is
  `floatLineTop`.
* `float_shrink_fit(min_c: u64, avail: u64, pref: u64) -> u64` is `shrinkFit`.
* `float_bfc_root(root: bool, floated: bool, abs_pos: bool, inline_block: bool, flow_root: bool,
  flex_item: bool, overflow_visible: bool) -> bool` is `bfcRoot`.
* `float_auto_height(bfc_root: bool, content: u64, float_bottom: u64) -> u64` is `autoHeight`.
* `float_effective(code: u8, display_none: bool, abs_pos: bool) -> u8` is `floatEff`.
* `float_clear_effective(code: u8, block_level: bool) -> u8` is `clearEff`.
-/
namespace Floats

open Grid (maxN le_maxN_left le_maxN_right maxN_le)

/-! ### Arithmetic and Boolean facts (no `propext`) -/

/-- The smaller of two numbers. -/
def minN (a b : Nat) : Nat := if a ≤ b then a else b

theorem minN_le_left (a b : Nat) : minN a b ≤ a := by
  unfold minN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact Nat.le_refl a
  · rw [if_neg h]; exact Nat.le_of_lt (Nat.lt_of_not_le h)

theorem minN_le_right (a b : Nat) : minN a b ≤ b := by
  unfold minN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact h
  · rw [if_neg h]; exact Nat.le_refl b

theorem le_minN {a b c : Nat} (ha : c ≤ a) (hb : c ≤ b) : c ≤ minN a b := by
  unfold minN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact ha
  · rw [if_neg h]; exact hb

theorem minN_cases (a b : Nat) : minN a b = a ∨ minN a b = b := by
  unfold minN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact Or.inl rfl
  · rw [if_neg h]; exact Or.inr rfl

theorem lt_maxN_cases {x a b : Nat} (h : x < maxN a b) : x < a ∨ x < b := by
  unfold maxN at h
  by_cases hab : a ≤ b
  · rw [if_pos hab] at h; exact Or.inr h
  · rw [if_neg hab] at h; exact Or.inl h

theorem and_true_l : ∀ {a b : Bool}, (a && b) = true → a = true
  | true, _, _ => rfl
  | false, _, h => h

theorem and_true_r : ∀ {a b : Bool}, (a && b) = true → b = true
  | true, _, h => h
  | false, _, h => Bool.noConfusion h

theorem and_intro : ∀ {a b : Bool}, a = true → b = true → (a && b) = true
  | true, true, _, _ => rfl

theorem or_true_elim : ∀ {a b : Bool}, (a || b) = true → a = true ∨ b = true
  | true, _, _ => Or.inl rfl
  | false, _, h => Or.inr h

theorem or_inl : ∀ {a : Bool} (b : Bool), a = true → (a || b) = true
  | true, _, _ => rfl

theorem or_inr : ∀ (a : Bool) {b : Bool}, b = true → (a || b) = true
  | true, _, _ => rfl
  | false, _, h => h

theorem or_false_l : ∀ {a b : Bool}, (a || b) = false → a = false
  | false, _, _ => rfl
  | true, _, h => Bool.noConfusion h

theorem or_false_r : ∀ {a b : Bool}, (a || b) = false → b = false
  | false, _, h => h
  | true, _, h => Bool.noConfusion h

theorem not_true_eq : ∀ {a : Bool}, (!a) = true → a = false
  | false, _ => rfl
  | true, h => Bool.noConfusion h

theorem sub_le_sub_right' {a b : Nat} (c : Nat) (h : a ≤ b) : a - c ≤ b - c := by
  cases Nat.le_total c a with
  | inl hca =>
      apply Arith.le_of_add_le_add_right c
      rw [Arith.sub_add_cancel a c hca, Arith.sub_add_cancel b c (Nat.le_trans hca h)]
      exact h
  | inr hac => rw [Arith.sub_eq_zero_of_le a c hac]; exact Nat.zero_le _

theorem le_sub_of_add_le' {a b c : Nat} (h : a + b ≤ c) : a ≤ c - b := by
  have e : a = a + b - b := (Arith.add_sub_cancel a b).symm
  rw [e]
  exact sub_le_sub_right' b h

theorem add3_le_mono {a b c a' b' c' : Nat} (ha : a ≤ a') (hb : b ≤ b') (hc : c ≤ c') :
    a + b + c ≤ a' + b' + c' :=
  Nat.add_le_add (Nat.add_le_add ha hb) hc

/-! ### Floated boxes and bands (CSS 2.1 9.5, 9.5.1) -/

/-- A placed float's margin box in the coordinates of its block formatting context (BFC).
    `left` is its side (`float: left`); `inset` is the distance from the BFC's content edge on
    that side to the float's outer edge on that side; `top` its outer top below the BFC's
    content top; `w` and `h` its outer (margin-box) width and height. A right float's insets
    are measured from the right, so a right float wider than its room overflows to the left
    without any coordinate going negative. -/
structure Fl where
  left : Bool
  inset : Nat
  top : Nat
  w : Nat
  h : Nat

/-- The outer bottom. -/
def Fl.bottom (f : Fl) : Nat := f.top + f.h

/-- The inner outer edge (a left float's right outer edge, a right float's left outer edge),
    as a distance from the BFC's edge on the float's side. -/
def Fl.edge (f : Fl) : Nat := f.inset + f.w

/-- `float_meets`: whether a float with outer top `top` and outer bottom `bottom` is in the
    band of height `h` at `y`: their vertical extents overlap (`[y, y + h)` and
    `[top, bottom)`), and for a band of height zero, the float spans `y` (CSS 2.1 9.5.1 rule 2:
    a box's top "must be lower than the bottom" of an earlier float it does not clear
    horizontally). Touching edges do not overlap. -/
def meetsF (y h top bottom : Nat) : Bool :=
  decide (y < bottom) && (decide (top ≤ y) || decide (top < y + h))

def meets (y h : Nat) (f : Fl) : Bool := meetsF y h f.top f.bottom

/-- `float_on_side`: whether `f` floats on side `left`. -/
def onSide (left : Bool) (f : Fl) : Bool := if left then f.left else !f.left

/-- `float_edge`: one step of `edgeOf`. -/
def edgeStep (sel m : Bool) (acc inset w : Nat) : Nat :=
  if (sel && m) = true then maxN acc (inset + w) else acc

/-- The edge of the band on side `left`, as a distance from the BFC's edge on that side: the
    containing block's own inset `base`, pushed in by every float on that side in the band. -/
def edgeOf (left : Bool) (y h base : Nat) : List Fl → Nat
  | [] => base
  | f :: r => edgeStep (onSide left f) (meets y h f) (edgeOf left y h base r) f.inset f.w

/-- Whether any float is in the band. -/
def anyMeets (y h : Nat) : List Fl → Bool
  | [] => false
  | f :: r => meets y h f || anyMeets y h r

/-- A containing block, as the insets of its content box from the BFC's left and right content
    edges. -/
structure Cb where
  a : Nat
  b : Nat

/-- `float_side_base`: the containing block's inset on side `left`. -/
def sideBase (c : Cb) (left : Bool) : Nat := if left then c.a else c.b

/-- The band's edge on side `left` within containing block `c`. -/
def edgeSide (c : Cb) (left : Bool) (y h : Nat) (F : List Fl) : Nat :=
  edgeOf left y h (sideBase c left) F

/-- `float_fits`: whether `need` fits between the edges `l` and `r` of a BFC of width `B`. -/
def fitsF (l need r B : Nat) : Bool := decide (l + need + r ≤ B)

/-- `float_band_ok`: a band takes the box when no float is in it, or the box fits. -/
def okF (any fits : Bool) : Bool := !any || fits

/-- Whether a box of width `need` and height `h` can go at `y` in containing block `c` of a BFC
    of width `B`, next to the floats `F`: 9.5.1 rules 2, 3 and 7 for a float, 9.5 ("If a
    shortened line box is too small to contain any content, then the line box is shifted
    downward ... until either some content fits or there are no more floats present") for a
    line box. -/
def bandOk (B : Nat) (c : Cb) (need y h : Nat) (F : List Fl) : Bool :=
  okF (anyMeets y h F) (fitsF (edgeSide c true y h F) need (edgeSide c false y h F) B)

/-- `float_lower`: one step of `lowerOf`. -/
def lowerStep (has : Bool) (acc : Nat) (m : Bool) (bottom : Nat) : Bool × Nat :=
  if m = true then (true, if has = true then minN acc bottom else bottom) else (has, acc)

/-- The highest outer bottom of the floats in the band (`false` when the band has none): the
    next position below `y` at which the band can widen. -/
def lowerOf (y h : Nat) : List Fl → Bool × Nat
  | [] => (false, 0)
  | f :: r => lowerStep (lowerOf y h r).1 (lowerOf y h r).2 (meets y h f) f.bottom

/-- The search down from `y` for the first band that takes the box (9.5.1 rule 8, "as high as
    possible"; 9.5 for line boxes): at most `n` moves, each to the next float bottom. -/
def findY (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) : Nat → Nat → Nat
  | 0, y => y
  | n + 1, y =>
      if bandOk B c need y h F = true then y
      else if (lowerOf y h F).1 = true then findY B c need h F n (lowerOf y h F).2 else y

/-- The number of floats whose outer bottom is below `y`. -/
def live (y : Nat) : List Fl → Nat
  | [] => 0
  | f :: r => live y r + (if y < f.bottom then 1 else 0)

/-! ### `clear` (CSS 2.1 9.5.2) and the start of the search (9.5.1 rules 4 to 6) -/

/-- `float_clears`: whether `clear` code `code` (0 `none`, 1 `left`, 2 `right`, 3 `both`) clears
    floats on side `left`. -/
def clears (code : Nat) (left : Bool) : Bool :=
  decide (code = 3) || (if left = true then decide (code = 1) else decide (code = 2))

/-- `float_clear_step`: one step of `clearY`. -/
def clearStep (code : Nat) (left : Bool) (acc bottom : Nat) : Nat :=
  if clears code left = true then maxN acc bottom else acc

/-- The lowest outer bottom of the earlier floats that `code` clears (zero when none). -/
def clearY (code : Nat) : List Fl → Nat
  | [] => 0
  | f :: r => clearStep code f.left (clearY code r) f.bottom

/-- The lowest outer top of the earlier floats (9.5.1 rule 5). -/
def topMax : List Fl → Nat
  | [] => 0
  | f :: r => maxN f.top (topMax r)

/-- The lowest outer bottom of the floats. -/
def bottomMax : List Fl → Nat
  | [] => 0
  | f :: r => maxN f.bottom (bottomMax r)

/-- `float_start`: where the search for a float's position starts: no higher than `y0` (the top
    of the current line box or the float's static position, rules 4 and 6), than any earlier
    float (rule 5), or than the bottom of any float it clears (9.5.2, "the top outer edge of the
    float must be below the bottom outer edge of all earlier left-floating boxes"). -/
def startOf (y0 tm cy : Nat) : Nat := maxN (maxN y0 tm) cy

/-- `clear` on a block box (9.5.2): its top border edge is placed at the greater of its
    hypothetical position `hyp` and the bottom outer edge of the lowest float it clears. -/
def clearTop (hyp code : Nat) (F : List Fl) : Nat := maxN hyp (clearY code F)

/-! ### Placing a float (CSS 2.1 9.5.1) -/

/-- A float to place: its side, its `clear` code, its containing block, the top `y0` its
    position may not be above (rules 4 and 6), and its outer width and height. -/
structure Req where
  left : Bool
  clear : Nat
  cb : Cb
  y0 : Nat
  w : Nat
  h : Nat

def startY (q : Req) (F : List Fl) : Nat := startOf q.y0 (topMax F) (clearY q.clear F)

/-- The outer top of a float placed after the floats `F` of its BFC: the highest band, from
    `startY`, that takes it (rule 8). At most one move per float. -/
def placeY (B : Nat) (q : Req) (F : List Fl) : Nat :=
  findY B q.cb q.w q.h F F.length (startY q F)

/-- The placed float: as far toward its side as the band allows (rule 9). -/
def place (B : Nat) (q : Req) (F : List Fl) : Fl :=
  ⟨q.left, edgeSide q.cb q.left (placeY B q F) q.h F, placeY B q F, q.w, q.h⟩

/-- Floats placed in document order (the list is newest first). -/
def placeAll (B : Nat) : List Req → List Fl
  | [] => []
  | q :: qs => place B q (placeAll B qs) :: placeAll B qs

/-- Horizontal separation of an earlier float `e` from a later float `f` in a BFC of width `B`:
    on the same side, `f` lies beyond `e` (9.5.1 rule 2: for left floats, "the left outer edge
    of the current box must be to the right of the right outer edge of the earlier box"); on
    opposite sides they do not meet (rule 3: "The right outer edge of a left-floating box may
    not be to the right of the left outer edge of any right-floating box that is next to it"). -/
def SepH (B : Nat) (e f : Fl) : Prop :=
  (e.left = f.left → e.edge ≤ f.inset) ∧ (e.left ≠ f.left → e.edge + f.edge ≤ B)

/-- A stack of placed floats (newest first): each is no higher than every earlier one (rule 5)
    and clears horizontally each earlier one whose bottom is below its top (rules 2 and 3). -/
def Stack (B : Nat) : List Fl → Prop
  | [] => True
  | f :: r => (∀ e, e ∈ r → e.top ≤ f.top ∧ (f.top < e.bottom → SepH B e f)) ∧ Stack B r

/-! ### Line boxes next to floats (CSS 2.1 9.5, 9.4.2) -/

/-- `float_avail`: the width between the band's edges, zero when they cross. -/
def availOf (B l r : Nat) : Nat := B - l - r

/-- The top of a line box of height `lh` whose first unbreakable content is `need` wide, laid
    from `y` next to the floats `F`. -/
def lineY (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) : Nat :=
  findY B c need lh F F.length y

/-- The line box's left edge, from the BFC's left content edge. -/
def lineLeft (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) : Nat :=
  edgeSide c true (lineY B c need lh y F) lh F

/-- The line box's width. -/
def lineAvail (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) : Nat :=
  availOf B (edgeSide c true (lineY B c need lh y F) lh F)
    (edgeSide c false (lineY B c need lh y F) lh F)

/-- `float_line_top`: a float met inside a line goes at the top of the current line box when
    the line is still empty or the float fits beside the `used` width of the line's content
    (`avail` wide); otherwise below it, at the line box's bottom (9.5.1 rule 6; 9.5 "a float is
    ... shifted to the left or right on the current line"). -/
def floatLineTop (empty : Bool) (used avail w top bottom : Nat) : Nat :=
  if (empty || decide (used + w ≤ avail)) = true then top else bottom

/-- `float_x`: the left outer edge of a float, from the BFC's left content edge, as a sign
    (`true` for non-negative) and a magnitude. -/
def xOf (left : Bool) (B inset w : Nat) : Bool × Nat :=
  if left = true then (true, inset)
  else if inset + w ≤ B then (true, B - (inset + w)) else (false, inset + w - B)

/-! ### Widths, heights and which boxes float (CSS 2.1 9.4.1, 9.7, 10.3.5, 10.6.3, 10.6.7) -/

/-- `float_shrink_fit`: a float with `width: auto` (10.3.5): "min(max(preferred minimum
    width, available width), preferred width)". -/
def shrinkFit (minC avail pref : Nat) : Nat := minN (maxN minC avail) pref

/-- `float_bfc_root`: boxes that establish a new block formatting context (9.4.1: "Floats,
    absolutely positioned elements, block containers (such as inline-blocks, table-cells, and
    table-captions) that are not block boxes, and block boxes with 'overflow' other than
    'visible'"; CSS Display 3: `display: flow-root`; CSS Flexbox 4 and Grid 6: flex and grid
    items; the root element). `overflowVisible` is true when both axes are `visible`. -/
def bfcRoot (root floated absPos inlineBlock flowRoot flexItem overflowVisible : Bool) : Bool :=
  root || floated || absPos || inlineBlock || flowRoot || flexItem || !overflowVisible

/-- `float_auto_height`: the content height of a block with `height: auto`: its in-flow content
    `content` (10.6.3: "floating boxes ... are ignored"), raised to the lowest float bottom of
    its BFC when it is a BFC root (10.6.7: "if the element has any floating descendants whose
    bottom margin edge is below the element's bottom content edge, then the height is increased
    to include those edges"). Both are measured from the box's content top. -/
def autoHeight (root : Bool) (content floatBottom : Nat) : Nat :=
  if root = true then maxN content floatBottom else content

/-- `float_effective`: the computed `float` (0 `none`, 1 `left`, 2 `right`) of a box with
    specified `float` `code` (9.7: with `display: none`, "'position' and 'float' do not
    apply"; "if 'position' has the value 'absolute' or 'fixed', the box is absolutely
    positioned, the computed value of 'float' is 'none'"). -/
def floatEff (code : Nat) (dispNone absPos : Bool) : Nat :=
  if (dispNone || absPos) = true then 0
  else if (decide (code = 1) || decide (code = 2)) = true then code else 0

/-- `float_clear_effective`: `clear` applies to block-level elements only (9.5.2, "Applies to:
    block-level elements"); floats are block-level (9.7). -/
def clearEff (code : Nat) (blockLevel : Bool) : Nat :=
  if (blockLevel && decide (code ≤ 3)) = true then code else 0


/-! ### Bands -/

theorem meets_lt {y h : Nat} {f : Fl} (hm : meets y h f = true) : y < f.bottom :=
  of_decide_eq_true (and_true_l hm)

/-- A float in the band at `y` is in the band at any lower `z` above its bottom. -/
theorem meets_mono {y z h : Nat} {f : Fl} (hyz : y ≤ z) (hz : z < f.bottom)
    (hm : meets y h f = true) : meets z h f = true := by
  apply and_intro (decide_eq_true hz)
  cases or_true_elim (and_true_r hm) with
  | inl ht => exact or_inl _ (decide_eq_true (Nat.le_trans (of_decide_eq_true ht) hyz))
  | inr ht =>
      exact or_inr _ (decide_eq_true
        (Nat.lt_of_lt_of_le (of_decide_eq_true ht) (Nat.add_le_add_right hyz h)))

/-- A float no lower than `y` is in the band at `y` exactly when its bottom is below `y`. -/
theorem meets_of_top {y h : Nat} {f : Fl} (ht : f.top ≤ y) (hb : y < f.bottom) :
    meets y h f = true :=
  and_intro (decide_eq_true hb) (or_inl _ (decide_eq_true ht))

/-- Overlapping vertical extents meet. -/
theorem meets_of_overlap {y h : Nat} {f : Fl} (h1 : f.top < y + h) (h2 : y < f.bottom) :
    meets y h f = true :=
  and_intro (decide_eq_true h2) (or_inr _ (decide_eq_true h1))

theorem onSide_of_eq : ∀ (l : Bool) (e : Fl), e.left = l → onSide l e = true
  | true, _, h => h
  | false, e, h => by show (!e.left) = true; rw [h]; rfl

theorem eq_of_onSide : ∀ (l : Bool) (e : Fl), onSide l e = true → e.left = l
  | true, _, h => h
  | false, _, h => not_true_eq h

theorem edgeOf_cons (left : Bool) (y h base : Nat) (f : Fl) (r : List Fl) :
    edgeOf left y h base (f :: r) =
      edgeStep (onSide left f) (meets y h f) (edgeOf left y h base r) f.inset f.w := rfl

theorem edgeStep_ge : ∀ (sel m : Bool) (acc inset w : Nat), acc ≤ edgeStep sel m acc inset w
  | true, true, acc, inset, w => le_maxN_left acc (inset + w)
  | true, false, acc, _, _ => Nat.le_refl acc
  | false, _, acc, _, _ => Nat.le_refl acc

theorem edgeStep_mono : ∀ (sel m1 m2 : Bool) {a b : Nat} (inset w : Nat), a ≤ b →
    (m1 = true → m2 = true) → edgeStep sel m1 a inset w ≤ edgeStep sel m2 b inset w
  | false, _, _, _, _, _, _, hab, _ => hab
  | true, false, false, _, _, _, _, hab, _ => hab
  | true, false, true, _, b, inset, w, hab, _ => Nat.le_trans hab (le_maxN_left b (inset + w))
  | true, true, false, _, _, _, _, _, hm => Bool.noConfusion (hm rfl)
  | true, true, true, _, b, inset, w, hab, _ =>
      maxN_le (Nat.le_trans hab (le_maxN_left b (inset + w))) (le_maxN_right b (inset + w))

theorem edgeOf_ge_base (left : Bool) (y h base : Nat) :
    ∀ F : List Fl, base ≤ edgeOf left y h base F
  | [] => Nat.le_refl base
  | _ :: r => Nat.le_trans (edgeOf_ge_base left y h base r) (edgeStep_ge _ _ _ _ _)

/-- Every float on side `left` in the band pushes the band's edge past its inner outer edge. -/
theorem edgeOf_ge_mem (left : Bool) (y h base : Nat) :
    ∀ (F : List Fl) (e : Fl), e ∈ F → onSide left e = true → meets y h e = true →
      e.edge ≤ edgeOf left y h base F
  | [], _, he, _, _ => nomatch he
  | f :: r, e, he, hs, hm => by
      cases he with
      | head =>
          rw [edgeOf_cons, hs, hm]
          exact le_maxN_right _ _
      | tail _ ht =>
          exact Nat.le_trans (edgeOf_ge_mem left y h base r e ht hs hm) (edgeStep_ge _ _ _ _ _)

/-- The band's edge is its base or a float's edge: nothing smaller is clear of the floats. -/
theorem edgeOf_below (left : Bool) (y h base x : Nat) :
    ∀ F : List Fl, x < edgeOf left y h base F →
      x < base ∨ ∃ e, e ∈ F ∧ onSide left e = true ∧ meets y h e = true ∧ x < e.edge
  | [], hx => Or.inl hx
  | f :: r, hx => by
      rw [edgeOf_cons] at hx
      cases hs : onSide left f with
      | false =>
          rw [hs] at hx
          cases edgeOf_below left y h base x r hx with
          | inl hb => exact Or.inl hb
          | inr he =>
              let ⟨e, hm, h1, h2, h3⟩ := he
              exact Or.inr ⟨e, List.Mem.tail f hm, h1, h2, h3⟩
      | true =>
          rw [hs] at hx
          cases hm : meets y h f with
          | false =>
              rw [hm] at hx
              cases edgeOf_below left y h base x r hx with
              | inl hb => exact Or.inl hb
              | inr he =>
                  let ⟨e, hm', h1, h2, h3⟩ := he
                  exact Or.inr ⟨e, List.Mem.tail f hm', h1, h2, h3⟩
          | true =>
              rw [hm] at hx
              cases lt_maxN_cases hx with
              | inl hl =>
                  cases edgeOf_below left y h base x r hl with
                  | inl hb => exact Or.inl hb
                  | inr he =>
                      let ⟨e, hm', h1, h2, h3⟩ := he
                      exact Or.inr ⟨e, List.Mem.tail f hm', h1, h2, h3⟩
              | inr hr => exact Or.inr ⟨f, List.Mem.head r, hs, hm, hr⟩

/-- The band's edge is at most any position past its base and every float edge in the band. -/
theorem edgeOf_le (left : Bool) (y h base x : Nat) (hb : base ≤ x) :
    ∀ F : List Fl, (∀ e, e ∈ F → onSide left e = true → meets y h e = true → e.edge ≤ x) →
      edgeOf left y h base F ≤ x
  | [], _ => hb
  | f :: r, hx => by
      have ih := edgeOf_le left y h base x hb r (fun e he => hx e (List.Mem.tail f he))
      rw [edgeOf_cons]
      cases hs : onSide left f with
      | false => exact ih
      | true =>
          cases hm : meets y h f with
          | false => exact ih
          | true => exact maxN_le ih (hx f (List.Mem.head r) hs hm)

/-- The edges only move in when the set of floats in the band grows. -/
theorem edgeOf_mono (left : Bool) (y z h1 h2 base : Nat) :
    ∀ F : List Fl, (∀ e, e ∈ F → meets y h1 e = true → meets z h2 e = true) →
      edgeOf left y h1 base F ≤ edgeOf left z h2 base F
  | [], _ => Nat.le_refl base
  | f :: r, hsub => by
      rw [edgeOf_cons, edgeOf_cons]
      exact edgeStep_mono _ _ _ f.inset f.w
        (edgeOf_mono left y z h1 h2 base r (fun e he => hsub e (List.Mem.tail f he)))
        (hsub f (List.Mem.head r))

theorem anyMeets_of_mem (y h : Nat) :
    ∀ (F : List Fl) (e : Fl), e ∈ F → meets y h e = true → anyMeets y h F = true
  | [], _, he, _ => nomatch he
  | f :: r, e, he, hm => by
      cases he with
      | head => exact or_inl _ hm
      | tail _ ht => exact or_inr _ (anyMeets_of_mem y h r e ht hm)

theorem anyMeets_witness (y h : Nat) :
    ∀ F : List Fl, anyMeets y h F = true → ∃ e, e ∈ F ∧ meets y h e = true
  | [], ha => Bool.noConfusion ha
  | f :: r, ha => by
      cases or_true_elim ha with
      | inl hm => exact ⟨f, List.Mem.head r, hm⟩
      | inr hr =>
          let ⟨e, he, hm⟩ := anyMeets_witness y h r hr
          exact ⟨e, List.Mem.tail f he, hm⟩

/-- With no float in the band, its edges are the containing block's. -/
theorem edgeOf_none (left : Bool) (y h base : Nat) :
    ∀ F : List Fl, anyMeets y h F = false → edgeOf left y h base F = base
  | [], _ => rfl
  | f :: r, ha => by
      rw [edgeOf_cons, or_false_l ha]
      cases onSide left f with
      | false => exact edgeOf_none left y h base r (or_false_r ha)
      | true => exact edgeOf_none left y h base r (or_false_r ha)

theorem lowerOf_cons (y h : Nat) (f : Fl) (r : List Fl) :
    lowerOf y h (f :: r) = lowerStep (lowerOf y h r).1 (lowerOf y h r).2 (meets y h f) f.bottom :=
  rfl

theorem lowerOf_fst (y h : Nat) : ∀ F : List Fl, (lowerOf y h F).1 = anyMeets y h F
  | [] => rfl
  | f :: r => by
      rw [lowerOf_cons]
      show _ = (meets y h f || anyMeets y h r)
      cases meets y h f with
      | true => rfl
      | false => exact lowerOf_fst y h r

/-- The next bottom is at most every bottom in the band. -/
theorem lowerOf_le (y h : Nat) :
    ∀ (F : List Fl) (e : Fl), e ∈ F → meets y h e = true → (lowerOf y h F).2 ≤ e.bottom
  | [], _, he, _ => nomatch he
  | f :: r, e, he, hm => by
      rw [lowerOf_cons]
      cases he with
      | head =>
          rw [hm]
          cases (lowerOf y h r).1 with
          | true => exact minN_le_right _ _
          | false => exact Nat.le_refl _
      | tail _ ht =>
          have ih := lowerOf_le y h r e ht hm
          have hhas : (lowerOf y h r).1 = true := by
            rw [lowerOf_fst]; exact anyMeets_of_mem y h r e ht hm
          cases meets y h f with
          | false => exact ih
          | true =>
              show (if (lowerOf y h r).1 = true then minN (lowerOf y h r).2 f.bottom
                else f.bottom) ≤ e.bottom
              rw [if_pos hhas]
              exact Nat.le_trans (minN_le_left _ _) ih

/-- The next bottom is the bottom of a float in the band. -/
theorem lowerOf_attained (y h : Nat) :
    ∀ F : List Fl, (lowerOf y h F).1 = true →
      ∃ e, e ∈ F ∧ meets y h e = true ∧ (lowerOf y h F).2 = e.bottom
  | [], hl => Bool.noConfusion hl
  | f :: r, hl => by
      rw [lowerOf_cons] at hl
      rw [lowerOf_cons]
      cases hm : meets y h f with
      | false =>
          rw [hm] at hl
          let ⟨e, he, hme, hb⟩ := lowerOf_attained y h r hl
          exact ⟨e, List.Mem.tail f he, hme, hb⟩
      | true =>
          cases hhas : (lowerOf y h r).1 with
          | false => exact ⟨f, List.Mem.head r, hm, rfl⟩
          | true =>
              show ∃ e, e ∈ f :: r ∧ meets y h e = true ∧
                (if true = true then minN (lowerOf y h r).2 f.bottom else f.bottom) = e.bottom
              rw [if_pos rfl]
              cases minN_cases (lowerOf y h r).2 f.bottom with
              | inl hmin =>
                  let ⟨e, he, hme, hb⟩ := lowerOf_attained y h r hhas
                  exact ⟨e, List.Mem.tail f he, hme, hmin.trans hb⟩
              | inr hmin => exact ⟨f, List.Mem.head r, hm, hmin⟩

/-! ### Searching down: every search ends, at the highest band that takes the box -/

theorem live_le_length (y : Nat) : ∀ F : List Fl, live y F ≤ F.length
  | [] => Nat.le_refl 0
  | f :: r => by
      show live y r + (if y < f.bottom then 1 else 0) ≤ r.length + 1
      by_cases hb : y < f.bottom
      · rw [if_pos hb]; exact Nat.add_le_add_right (live_le_length y r) 1
      · rw [if_neg hb]; exact Nat.le_trans (live_le_length y r) (Nat.le_succ _)

theorem live_mono {y z : Nat} (hyz : y ≤ z) : ∀ F : List Fl, live z F ≤ live y F
  | [] => Nat.le_refl 0
  | f :: r => by
      show live z r + (if z < f.bottom then 1 else 0) ≤ live y r + (if y < f.bottom then 1 else 0)
      by_cases hz : z < f.bottom
      · rw [if_pos hz, if_pos (Nat.lt_of_le_of_lt hyz hz)]
        exact Nat.add_le_add_right (live_mono hyz r) 1
      · rw [if_neg hz]
        exact Nat.le_trans (live_mono hyz r) (Nat.le_add_right _ _)

/-- Moving past a float's bottom leaves fewer floats below. -/
theorem live_drop {y z : Nat} (hyz : y ≤ z) :
    ∀ (F : List Fl) (e : Fl), e ∈ F → y < e.bottom → e.bottom ≤ z → live z F < live y F
  | [], _, he, _, _ => nomatch he
  | f :: r, e, he, hy, hz => by
      show live z r + (if z < f.bottom then 1 else 0) < live y r + (if y < f.bottom then 1 else 0)
      cases he with
      | head =>
          rw [if_neg (Nat.not_lt_of_le hz), if_pos hy]
          exact Nat.lt_succ_of_le (live_mono hyz r)
      | tail _ ht =>
          have ih := live_drop hyz r e ht hy hz
          by_cases hzf : z < f.bottom
          · rw [if_pos hzf, if_pos (Nat.lt_of_le_of_lt hyz hzf)]
            exact Nat.add_lt_add_right ih 1
          · rw [if_neg hzf]
            exact Nat.lt_of_lt_of_le ih (Nat.le_add_right _ _)

theorem live_pos (y : Nat) : ∀ (F : List Fl) (e : Fl), e ∈ F → y < e.bottom → 0 < live y F
  | [], _, he, _ => nomatch he
  | f :: r, e, he, hy => by
      show 0 < live y r + (if y < f.bottom then 1 else 0)
      cases he with
      | head => rw [if_pos hy]; exact Nat.succ_pos _
      | tail _ ht => exact Nat.lt_of_lt_of_le (live_pos y r e ht hy) (Nat.le_add_right _ _)

/-- A band with no float in it takes any box. -/
theorem bandOk_of_none (B : Nat) (c : Cb) (need y h : Nat) (F : List Fl)
    (ha : anyMeets y h F = false) : bandOk B c need y h F = true := by
  unfold bandOk okF; rw [ha]; rfl

/-- A band that does not take the box has a float in it, and the box does not fit. -/
theorem bandOk_false {B : Nat} {c : Cb} {need y h : Nat} {F : List Fl}
    (hb : bandOk B c need y h F = false) :
    anyMeets y h F = true ∧ B < edgeSide c true y h F + need + edgeSide c false y h F := by
  cases ha : anyMeets y h F with
  | false => rw [bandOk_of_none B c need y h F ha] at hb; exact Bool.noConfusion hb
  | true =>
      refine ⟨rfl, ?_⟩
      have hf : fitsF (edgeSide c true y h F) need (edgeSide c false y h F) B = false := by
        have e := hb
        unfold bandOk okF at e
        rw [ha] at e
        exact e
      exact Nat.lt_of_not_le (of_decide_eq_false hf)

/-- A band with a float in it takes the box only where it fits. -/
theorem bandOk_fits {B : Nat} {c : Cb} {need y h : Nat} {F : List Fl}
    (hb : bandOk B c need y h F = true) (ha : anyMeets y h F = true) :
    edgeSide c true y h F + need + edgeSide c false y h F ≤ B := by
  have e := hb
  unfold bandOk okF at e
  rw [ha] at e
  exact of_decide_eq_true e

/-- Between a band that does not take the box and the next float bottom, no band does. -/
theorem bandOk_below {B : Nat} {c : Cb} {need y h z : Nat} {F : List Fl}
    (hb : bandOk B c need y h F = false) (hyz : y ≤ z) (hz : z < (lowerOf y h F).2) :
    bandOk B c need z h F = false := by
  have ⟨ha, hlt⟩ := bandOk_false hb
  have hsub : ∀ e, e ∈ F → meets y h e = true → meets z h e = true := fun e he hm =>
    meets_mono hyz (Nat.lt_of_lt_of_le hz (lowerOf_le y h F e he hm)) hm
  have ⟨e, he, hm⟩ := anyMeets_witness y h F ha
  have haz : anyMeets z h F = true := anyMeets_of_mem z h F e he (hsub e he hm)
  have hl := edgeOf_mono true y z h h (sideBase c true) F hsub
  have hr := edgeOf_mono false y z h h (sideBase c false) F hsub
  have hfz : fitsF (edgeSide c true z h F) need (edgeSide c false z h F) B = false :=
    decide_eq_false (Nat.not_le_of_gt
      (Nat.lt_of_lt_of_le hlt (add3_le_mono hl (Nat.le_refl need) hr)))
  unfold bandOk okF; rw [haz, hfz]; rfl

theorem findY_ge (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) :
    ∀ (n y : Nat), y ≤ findY B c need h F n y
  | 0, y => Nat.le_refl y
  | n + 1, y => by
      unfold findY
      by_cases hok : bandOk B c need y h F = true
      · rw [if_pos hok]; exact Nat.le_refl y
      · rw [if_neg hok]
        by_cases hl : (lowerOf y h F).1 = true
        · rw [if_pos hl]
          have ⟨e, _, hm, hb⟩ := lowerOf_attained y h F hl
          have hy : y < (lowerOf y h F).2 := by rw [hb]; exact meets_lt hm
          exact Nat.le_trans (Nat.le_of_lt hy) (findY_ge B c need h F n _)
        · rw [if_neg hl]; exact Nat.le_refl y

/-- The search ends in a band that takes the box, given one move per float still below. -/
theorem findY_ok (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) :
    ∀ (n y : Nat), live y F ≤ n → bandOk B c need (findY B c need h F n y) h F = true
  | 0, y, hn => by
      show bandOk B c need y h F = true
      cases ha : anyMeets y h F with
      | false => exact bandOk_of_none B c need y h F ha
      | true =>
          have ⟨e, he, hm⟩ := anyMeets_witness y h F ha
          exact absurd (Nat.lt_of_lt_of_le (live_pos y F e he (meets_lt hm)) hn)
            (Nat.lt_irrefl 0)
  | n + 1, y, hn => by
      unfold findY
      by_cases hok : bandOk B c need y h F = true
      · rw [if_pos hok]; exact hok
      · rw [if_neg hok]
        by_cases hl : (lowerOf y h F).1 = true
        · rw [if_pos hl]
          have ⟨e, he, hm, hb⟩ := lowerOf_attained y h F hl
          have hy : y < (lowerOf y h F).2 := by rw [hb]; exact meets_lt hm
          have hd : live (lowerOf y h F).2 F < live y F :=
            live_drop (Nat.le_of_lt hy) F e he (meets_lt hm) (by rw [hb]; exact Nat.le_refl _)
          exact findY_ok B c need h F n _
            (Nat.le_of_lt_succ (Nat.lt_of_lt_of_le hd hn))
        · rw [lowerOf_fst] at hl
          cases ha : anyMeets y h F with
          | true => exact absurd ha hl
          | false => exact absurd (bandOk_of_none B c need y h F ha) hok

/-- No band between the start of the search and its end takes the box. -/
theorem findY_highest (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) :
    ∀ (n y z : Nat), y ≤ z → z < findY B c need h F n y → bandOk B c need z h F = false
  | 0, _, _, hyz, hz => absurd (Nat.lt_of_le_of_lt hyz hz) (Nat.lt_irrefl _)
  | n + 1, y, z, hyz, hz => by
      unfold findY at hz
      by_cases hok : bandOk B c need y h F = true
      · rw [if_pos hok] at hz; exact absurd (Nat.lt_of_le_of_lt hyz hz) (Nat.lt_irrefl _)
      · rw [if_neg hok] at hz
        have hf : bandOk B c need y h F = false := by
          cases hb : bandOk B c need y h F with
          | false => rfl
          | true => exact absurd hb hok
        by_cases hl : (lowerOf y h F).1 = true
        · rw [if_pos hl] at hz
          by_cases hzl : z < (lowerOf y h F).2
          · exact bandOk_below hf hyz hzl
          · exact findY_highest B c need h F n _ z (Nat.le_of_not_lt hzl) hz
        · rw [if_neg hl] at hz; exact absurd (Nat.lt_of_le_of_lt hyz hz) (Nat.lt_irrefl _)

/-- A band that already takes the box keeps it there. -/
theorem findY_stays (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) (n y : Nat)
    (hok : bandOk B c need y h F = true) : findY B c need h F n y = y := by
  cases n with
  | zero => rfl
  | succ n => unfold findY; rw [if_pos hok]

/-! ### `clear` -/

theorem clears_none (l : Bool) : clears 0 l = false := by cases l <;> rfl

theorem clears_both (l : Bool) : clears 3 l = true := rfl

theorem clears_left_only : clears 1 true = true ∧ clears 1 false = false := ⟨rfl, rfl⟩

theorem clears_right_only : clears 2 false = true ∧ clears 2 true = false := ⟨rfl, rfl⟩

theorem clearY_ge (code : Nat) :
    ∀ (F : List Fl) (e : Fl), e ∈ F → clears code e.left = true → e.bottom ≤ clearY code F
  | [], _, he, _ => nomatch he
  | f :: r, e, he, hc => by
      show e.bottom ≤ clearStep code f.left (clearY code r) f.bottom
      unfold clearStep
      cases he with
      | head => rw [if_pos hc]; exact le_maxN_right _ _
      | tail _ ht =>
          have ih := clearY_ge code r e ht hc
          by_cases hf : clears code f.left = true
          · rw [if_pos hf]; exact Nat.le_trans ih (le_maxN_left _ _)
          · rw [if_neg hf]; exact ih

theorem clearY_le (code v : Nat) :
    ∀ F : List Fl, (∀ e, e ∈ F → clears code e.left = true → e.bottom ≤ v) → clearY code F ≤ v
  | [], _ => Nat.zero_le v
  | f :: r, hv => by
      show clearStep code f.left (clearY code r) f.bottom ≤ v
      have ih := clearY_le code v r (fun e he => hv e (List.Mem.tail f he))
      unfold clearStep
      by_cases hf : clears code f.left = true
      · rw [if_pos hf]; exact maxN_le ih (hv f (List.Mem.head r) hf)
      · rw [if_neg hf]; exact ih

/-- `clear: none` clears nothing. -/
theorem clearY_none (F : List Fl) : clearY 0 F = 0 :=
  Nat.le_antisymm (clearY_le 0 0 F (fun e _ hc => by rw [clears_none] at hc; exact Bool.noConfusion hc))
    (Nat.zero_le _)

/-- A block with `clear` is placed below every float it clears (9.5.2). -/
theorem clear_block_below (hyp code : Nat) (F : List Fl) (e : Fl) (he : e ∈ F)
    (hc : clears code e.left = true) : e.bottom ≤ clearTop hyp code F :=
  Nat.le_trans (clearY_ge code F e he hc) (le_maxN_right _ _)

/-- A block with `clear` is never above its hypothetical position. -/
theorem clear_block_hyp (hyp code : Nat) (F : List Fl) : hyp ≤ clearTop hyp code F :=
  le_maxN_left _ _

/-- Clearance is added only when needed: a block already below every float it clears stays at
    its hypothetical position. -/
theorem clear_block_exact (hyp code : Nat) (F : List Fl)
    (h : ∀ e, e ∈ F → clears code e.left = true → e.bottom ≤ hyp) : clearTop hyp code F = hyp :=
  Grid.maxN_of_ge (clearY_le code hyp F h)

theorem topMax_ge : ∀ (F : List Fl) (e : Fl), e ∈ F → e.top ≤ topMax F
  | [], _, he => nomatch he
  | f :: r, e, he => by
      cases he with
      | head => exact le_maxN_left _ _
      | tail _ ht => exact Nat.le_trans (topMax_ge r e ht) (le_maxN_right _ _)

theorem bottomMax_ge : ∀ (F : List Fl) (e : Fl), e ∈ F → e.bottom ≤ bottomMax F
  | [], _, he => nomatch he
  | f :: r, e, he => by
      cases he with
      | head => exact le_maxN_left _ _
      | tail _ ht => exact Nat.le_trans (bottomMax_ge r e ht) (le_maxN_right _ _)

theorem start_ge_y0 (y0 tm cy : Nat) : y0 ≤ startOf y0 tm cy :=
  Nat.le_trans (le_maxN_left y0 tm) (le_maxN_left _ _)

theorem start_ge_top (y0 tm cy : Nat) : tm ≤ startOf y0 tm cy :=
  Nat.le_trans (le_maxN_right y0 tm) (le_maxN_left _ _)

theorem start_ge_clear (y0 tm cy : Nat) : cy ≤ startOf y0 tm cy := le_maxN_right _ _

/-! ### Placing a float: what must be impossible -/

theorem place_left (B : Nat) (q : Req) (F : List Fl) : (place B q F).left = q.left := rfl

theorem place_top (B : Nat) (q : Req) (F : List Fl) : (place B q F).top = placeY B q F := rfl

theorem place_size (B : Nat) (q : Req) (F : List Fl) :
    (place B q F).w = q.w ∧ (place B q F).h = q.h := ⟨rfl, rfl⟩

theorem placeY_ge_start (B : Nat) (q : Req) (F : List Fl) : startY q F ≤ placeY B q F :=
  findY_ge B q.cb q.w q.h F F.length (startY q F)

/-- The band at a placed float's top takes it. -/
theorem place_ok (B : Nat) (q : Req) (F : List Fl) :
    bandOk B q.cb q.w (placeY B q F) q.h F = true :=
  findY_ok B q.cb q.w q.h F F.length (startY q F) (live_le_length _ F)

/-- Rules 4 and 6: a float's outer top is never above `y0` (the containing block's top, the
    current line box's top). -/
theorem place_not_above_y0 (B : Nat) (q : Req) (F : List Fl) : q.y0 ≤ (place B q F).top :=
  Nat.le_trans (start_ge_y0 _ _ _) (placeY_ge_start B q F)

/-- Rule 5: a float's outer top is never above an earlier float's outer top. -/
theorem place_not_above_earlier (B : Nat) (q : Req) (F : List Fl) (e : Fl) (he : e ∈ F) :
    e.top ≤ (place B q F).top :=
  Nat.le_trans (topMax_ge F e he) (Nat.le_trans (start_ge_top _ _ _) (placeY_ge_start B q F))

/-- 9.5.2: a float with `clear` has its outer top at or below the outer bottom of every earlier
    float it clears. -/
theorem place_clears (B : Nat) (q : Req) (F : List Fl) (e : Fl) (he : e ∈ F)
    (hc : clears q.clear e.left = true) : e.bottom ≤ (place B q F).top :=
  Nat.le_trans (clearY_ge q.clear F e he hc)
    (Nat.le_trans (start_ge_clear _ _ _) (placeY_ge_start B q F))

/-- Rule 1: a float's outer edge on its side is never outside its containing block (a left
    float's left outer edge is never left of the containing block's left edge; a right float's
    right outer edge never right of its right edge). -/
theorem place_inside (B : Nat) (q : Req) (F : List Fl) :
    sideBase q.cb q.left ≤ (place B q F).inset :=
  edgeOf_ge_base _ _ _ _ F

/-- With no float in its band, a float sits against its containing block's edge. -/
theorem place_alone (B : Nat) (q : Req) (F : List Fl)
    (ha : anyMeets (placeY B q F) q.h F = false) : (place B q F).inset = sideBase q.cb q.left :=
  edgeOf_none _ _ _ _ F ha

/-- Rules 2 and 3: a placed float does not overlap any earlier float in its band. -/
theorem place_sep (B : Nat) (q : Req) (F : List Fl) (e : Fl) (he : e ∈ F)
    (hm : meets (placeY B q F) q.h e = true) : SepH B e (place B q F) := by
  have ha : anyMeets (placeY B q F) q.h F = true := anyMeets_of_mem _ _ F e he hm
  have hfit := bandOk_fits (place_ok B q F) ha
  refine ⟨fun hs => ?_, fun hs => ?_⟩
  · exact edgeOf_ge_mem q.left _ _ _ F e he (onSide_of_eq q.left e hs) hm
  · show e.edge + (edgeSide q.cb q.left (placeY B q F) q.h F + q.w) ≤ B
    cases hq : q.left with
    | true =>
        have hel : e.left = false := by
          cases hx : e.left with
          | false => rfl
          | true => exact absurd (hx.trans hq.symm) hs
        have hr := edgeOf_ge_mem false (placeY B q F) q.h (sideBase q.cb false) F e he
          (onSide_of_eq false e hel) hm
        refine Nat.le_trans (Nat.add_le_add_right hr _) ?_
        rw [Nat.add_comm]
        exact hfit
    | false =>
        have hel : e.left = true := by
          cases hx : e.left with
          | true => rfl
          | false => exact absurd (hx.trans hq.symm) hs
        have hl := edgeOf_ge_mem true (placeY B q F) q.h (sideBase q.cb true) F e he
          (onSide_of_eq true e hel) hm
        refine Nat.le_trans (Nat.add_le_add_right hl _) ?_
        rw [Nat.add_comm (edgeSide q.cb false (placeY B q F) q.h F) q.w, ← Nat.add_assoc]
        exact hfit

/-- Rules 2 and 3 as CSS 2.1 states them: for each earlier float, either the placed float's top
    is at or below its bottom, or the two are horizontally clear of each other. -/
theorem place_rule_2_3 (B : Nat) (q : Req) (F : List Fl) (e : Fl) (he : e ∈ F)
    (hlow : (place B q F).top < e.bottom) : SepH B e (place B q F) :=
  place_sep B q F e he (meets_of_top (place_not_above_earlier B q F e he) hlow)

/-- Rule 7: a float with another float in its band does not stick out of its containing block
    on the far side. -/
theorem place_rule_7 (B : Nat) (q : Req) (F : List Fl)
    (ha : anyMeets (placeY B q F) q.h F = true) :
    (place B q F).edge + sideBase q.cb (!q.left) ≤ B := by
  have hfit := bandOk_fits (place_ok B q F) ha
  show edgeSide q.cb q.left (placeY B q F) q.h F + q.w + sideBase q.cb (!q.left) ≤ B
  cases hq : q.left with
  | true =>
      exact Nat.le_trans (Nat.add_le_add_left (edgeOf_ge_base _ _ _ _ F) _) hfit
  | false =>
      have hb := edgeOf_ge_base true (placeY B q F) q.h (sideBase q.cb true) F
      refine Nat.le_trans (Nat.add_le_add_left hb _) ?_
      show edgeSide q.cb false (placeY B q F) q.h F + q.w + edgeSide q.cb true (placeY B q F) q.h F
        ≤ B
      rw [Nat.add_comm (edgeSide q.cb false (placeY B q F) q.h F + q.w),
        Nat.add_comm (edgeSide q.cb false (placeY B q F) q.h F) q.w, ← Nat.add_assoc]
      exact hfit

/-- Rule 9: a float is as far toward its side as it can go: any position nearer that side is
    outside its containing block or overlaps an earlier float in its band. -/
theorem place_rule_9 (B : Nat) (q : Req) (F : List Fl) (x : Nat) (hx : x < (place B q F).inset) :
    x < sideBase q.cb q.left ∨
      ∃ e, e ∈ F ∧ e.left = q.left ∧ meets (placeY B q F) q.h e = true ∧ x < e.edge := by
  cases edgeOf_below q.left _ _ _ x F hx with
  | inl hb => exact Or.inl hb
  | inr he =>
      let ⟨e, hm, hs, hme, hlt⟩ := he
      exact Or.inr ⟨e, hm, eq_of_onSide q.left e hs, hme, hlt⟩

/-- Rule 8: a float is as high as it can go: at every position between the start of its search
    and its top there is a float in the band and no room for it. -/
theorem place_rule_8 (B : Nat) (q : Req) (F : List Fl) (z : Nat) (hz0 : startY q F ≤ z)
    (hz : z < (place B q F).top) : bandOk B q.cb q.w z q.h F = false :=
  findY_highest B q.cb q.w q.h F F.length (startY q F) z hz0 hz

/-- No room at a band: wherever the float sits at or beyond the band's edge on its side, it
    reaches past the edge on the other side. -/
theorem no_room (B : Nat) (q : Req) (F : List Fl) (z : Nat)
    (hb : bandOk B q.cb q.w z q.h F = false) (x : Nat) (hx0 : sideBase q.cb q.left ≤ x)
    (hx : ∀ e, e ∈ F → e.left = q.left → meets z q.h e = true → e.edge ≤ x) :
    B < x + q.w + edgeSide q.cb (!q.left) z q.h F := by
  have ⟨_, hlt⟩ := bandOk_false hb
  have hle : edgeSide q.cb q.left z q.h F ≤ x :=
    edgeOf_le q.left z q.h _ x hx0 F (fun e he hs hm => hx e he (eq_of_onSide q.left e hs) hm)
  cases hq : q.left with
  | true =>
      rw [hq] at hle
      exact Nat.lt_of_lt_of_le hlt (add3_le_mono hle (Nat.le_refl _) (Nat.le_refl _))
  | false =>
      rw [hq] at hle
      refine Nat.lt_of_lt_of_le hlt ?_
      show edgeSide q.cb true z q.h F + q.w + edgeSide q.cb false z q.h F ≤
        x + q.w + edgeSide q.cb true z q.h F
      rw [Nat.add_comm (edgeSide q.cb true z q.h F) q.w, Nat.add_assoc,
        Nat.add_comm (edgeSide q.cb true z q.h F), ← Nat.add_assoc, Nat.add_comm q.w]
      exact Nat.add_le_add_right (Nat.add_le_add_right hle _) _

/-- Every float placed in document order: rules 2, 3 and 5 hold between every pair. -/
theorem placeAll_stack (B : Nat) : ∀ qs : List Req, Stack B (placeAll B qs)
  | [] => trivial
  | q :: qs =>
      ⟨fun e he => ⟨place_not_above_earlier B q (placeAll B qs) e he,
          place_rule_2_3 B q (placeAll B qs) e he⟩,
        placeAll_stack B qs⟩

/-! ### Line boxes: what must be impossible -/

/-- A line box's band takes its content. -/
theorem line_ok (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) :
    bandOk B c need (lineY B c need lh y F) lh F = true :=
  findY_ok B c need lh F F.length y (live_le_length _ F)

/-- A line box is never above where it was laid. -/
theorem line_not_above (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) :
    y ≤ lineY B c need lh y F :=
  findY_ge B c need lh F F.length y

/-- A line box moves down only past bands with a float in them and no room for its content. -/
theorem line_highest (B : Nat) (c : Cb) (need lh y z : Nat) (F : List Fl) (hz0 : y ≤ z)
    (hz : z < lineY B c need lh y F) : bandOk B c need z lh F = false :=
  findY_highest B c need lh F F.length y z hz0 hz

/-- A line box with room for its content stays put. -/
theorem line_stays (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl)
    (hok : bandOk B c need y lh F = true) : lineY B c need lh y F = y :=
  findY_stays B c need lh F F.length y hok

/-- The available width is never more than the containing block's width. -/
theorem avail_le_cb (B : Nat) (c : Cb) (y h : Nat) (F : List Fl) :
    availOf B (edgeSide c true y h F) (edgeSide c false y h F) ≤ B - c.a - c.b :=
  Nat.le_trans
    (sub_le_sub_right' _ (Grid.sub_le_sub_left' B (edgeOf_ge_base true y h c.a F)))
    (Grid.sub_le_sub_left' _ (edgeOf_ge_base false y h c.b F))

/-- The available width is never negative: when the edges cross it is zero. -/
theorem avail_zero (B l r : Nat) (h : B ≤ l + r) : availOf B l r = 0 := by
  unfold availOf; rw [Grid.sub_sub']; exact Arith.sub_eq_zero_of_le B _ h

/-- Otherwise the line box fills exactly the room between the edges. -/
theorem avail_exact (B l r : Nat) (h : l + r ≤ B) : l + availOf B l r + r = B := by
  unfold availOf
  have hr : r ≤ B - l := le_sub_of_add_le' (by rw [Nat.add_comm]; exact h)
  rw [Nat.add_assoc, Arith.sub_add_cancel _ _ hr, Grid.add_sub_of_le' (Nat.le_trans
    (Nat.le_add_right l r) h)]

/-- A line box next to floats has room for its first content. -/
theorem line_fits (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl)
    (ha : anyMeets (lineY B c need lh y F) lh F = true) : need ≤ lineAvail B c need lh y F := by
  have hfit := bandOk_fits (line_ok B c need lh y F) ha
  unfold lineAvail availOf
  apply le_sub_of_add_le'
  apply le_sub_of_add_le'
  rw [Nat.add_comm (need + _), ← Nat.add_assoc]
  exact hfit

/-- With no float beside it, a line box is the containing block's content box. -/
theorem line_no_floats (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl)
    (ha : anyMeets (lineY B c need lh y F) lh F = false) :
    lineLeft B c need lh y F = c.a ∧ lineAvail B c need lh y F = B - c.a - c.b := by
  refine ⟨edgeOf_none true _ _ _ F ha, ?_⟩
  unfold lineAvail
  rw [edgeSide, edgeSide, edgeOf_none true _ _ _ F ha, edgeOf_none false _ _ _ F ha]
  rfl

/-- A line box never overlaps a left float beside it. -/
theorem line_clear_left (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) (e : Fl) (he : e ∈ F)
    (hl : e.left = true) (hm : meets (lineY B c need lh y F) lh e = true) :
    e.edge ≤ lineLeft B c need lh y F :=
  edgeOf_ge_mem true _ _ _ F e he (onSide_of_eq true e hl) hm

theorem avail_right (B l r x : Nat) (hx : x ≤ r) (h : l + r ≤ B) : l + availOf B l r + x ≤ B :=
  Nat.le_trans (Nat.add_le_add_left hx _) (Nat.le_of_eq (avail_exact B l r h))

/-- A line box never overlaps a right float beside it: its right end, `lineLeft + lineAvail`,
    stays left of the float's left outer edge `B - e.edge`. -/
theorem line_clear_right (B : Nat) (c : Cb) (need lh y : Nat) (F : List Fl) (e : Fl)
    (he : e ∈ F) (hl : e.left = false) (hm : meets (lineY B c need lh y F) lh e = true) :
    lineLeft B c need lh y F + lineAvail B c need lh y F + e.edge ≤ B := by
  have hr := edgeOf_ge_mem false (lineY B c need lh y F) lh c.b F e he (onSide_of_eq false e hl) hm
  have hfit := bandOk_fits (line_ok B c need lh y F) (anyMeets_of_mem _ _ F e he hm)
  exact avail_right B _ _ _ hr
    (Nat.le_trans (Nat.add_le_add_right (Nat.le_add_right _ need) _) hfit)

/-! ### In-line floats, positions, widths and heights -/

/-- Rule 6: a float met inside a line is never placed above the line box's top. -/
theorem lineTop_not_above (empty : Bool) (used avail w top bottom : Nat) (h : top ≤ bottom) :
    top ≤ floatLineTop empty used avail w top bottom := by
  unfold floatLineTop
  by_cases hc : (empty || decide (used + w ≤ avail)) = true
  · rw [if_pos hc]; exact Nat.le_refl top
  · rw [if_neg hc]; exact h

theorem lineTop_fits (empty : Bool) (used avail w top bottom : Nat) (h : used + w ≤ avail) :
    floatLineTop empty used avail w top bottom = top := by
  unfold floatLineTop; rw [if_pos (or_inr empty (decide_eq_true h))]

theorem lineTop_empty (used avail w top bottom : Nat) :
    floatLineTop true used avail w top bottom = top := rfl

theorem lineTop_below (used avail w top bottom : Nat) (h : avail < used + w) :
    floatLineTop false used avail w top bottom = bottom := by
  unfold floatLineTop
  rw [show (false || decide (used + w ≤ avail)) = false from decide_eq_false (Nat.not_le_of_gt h)]
  rfl

/-- A left float's left outer edge is its inset, never negative. -/
theorem x_left (B inset w : Nat) : xOf true B inset w = (true, inset) := rfl

/-- A right float that fits has its right outer edge at its inset from the BFC's right edge. -/
theorem x_right (B inset w : Nat) (h : inset + w ≤ B) :
    (xOf false B inset w).1 = true ∧ (xOf false B inset w).2 + (inset + w) = B := by
  unfold xOf
  rw [if_neg (fun hc : false = true => Bool.noConfusion hc), if_pos h]
  exact ⟨rfl, Arith.sub_add_cancel B _ h⟩

/-- A right float wider than its room overflows to the left (negative left edge). -/
theorem x_right_overflow (B inset w : Nat) (h : B < inset + w) :
    (xOf false B inset w).1 = false ∧ (xOf false B inset w).2 + B = inset + w := by
  unfold xOf
  rw [if_neg (fun hc : false = true => Bool.noConfusion hc), if_neg (Nat.not_le_of_gt h)]
  exact ⟨rfl, Arith.sub_add_cancel _ B (Nat.le_of_lt h)⟩

theorem shrinkFit_le_pref (minC avail pref : Nat) : shrinkFit minC avail pref ≤ pref :=
  minN_le_right _ _

theorem shrinkFit_ge_min (minC avail pref : Nat) (h : minC ≤ pref) :
    minC ≤ shrinkFit minC avail pref :=
  le_minN (le_maxN_left _ _) h

theorem shrinkFit_le_avail (minC avail pref : Nat) (h : minC ≤ avail) :
    shrinkFit minC avail pref ≤ avail :=
  Nat.le_trans (minN_le_left _ _) (Nat.le_of_eq (Grid.maxN_of_le h))

theorem shrinkFit_avail (minC avail pref : Nat) (h1 : minC ≤ avail) (h2 : avail ≤ pref) :
    shrinkFit minC avail pref = avail :=
  Nat.le_antisymm (shrinkFit_le_avail minC avail pref h1)
    (le_minN (Nat.le_of_eq (Grid.maxN_of_le h1).symm) h2)

/-- `overflow` other than `visible` makes a block a BFC root. -/
theorem bfcRoot_overflow (root floated absPos inlineBlock flowRoot flexItem : Bool) :
    bfcRoot root floated absPos inlineBlock flowRoot flexItem false = true := by
  unfold bfcRoot; exact or_inr _ rfl

/-- `display: flow-root` makes a block a BFC root. -/
theorem bfcRoot_flowRoot (root floated absPos inlineBlock flexItem ov : Bool) :
    bfcRoot root floated absPos inlineBlock true flexItem ov = true := by
  unfold bfcRoot; exact or_inl _ (or_inl _ (or_inr _ rfl))

/-- A float is a BFC root. -/
theorem bfcRoot_float (root absPos inlineBlock flowRoot flexItem ov : Bool) :
    bfcRoot root true absPos inlineBlock flowRoot flexItem ov = true := by
  unfold bfcRoot
  exact or_inl _ (or_inl _ (or_inl _ (or_inl _ (or_inl _ (or_inr _ rfl)))))

/-- An in-flow, non-root block box with `overflow: visible` is not a BFC root. -/
theorem bfcRoot_plain_block : bfcRoot false false false false false false true = false := rfl

/-- A BFC root's auto height includes every float of its BFC (10.6.7). -/
theorem bfc_height_covers_floats (content : Nat) (F : List Fl) (e : Fl) (he : e ∈ F) :
    e.bottom ≤ autoHeight true content (bottomMax F) :=
  Nat.le_trans (bottomMax_ge F e he) (le_maxN_right _ _)

theorem bfc_height_covers_content (root : Bool) (content fb : Nat) :
    content ≤ autoHeight root content fb := by
  cases root with
  | true => exact le_maxN_left _ _
  | false => exact Nat.le_refl _

/-- A BFC root's auto height is no taller than its content and floats need. -/
theorem bfc_height_exact (content : Nat) (F : List Fl) :
    autoHeight true content (bottomMax F) = maxN content (bottomMax F) := rfl

/-- Any other block's auto height ignores floats (10.6.3). -/
theorem nonroot_height_ignores_floats (content fb : Nat) : autoHeight false content fb = content :=
  rfl

/-- 9.7: an absolutely positioned box does not float. -/
theorem floatEff_abs (code : Nat) (dispNone : Bool) : floatEff code dispNone true = 0 := by
  unfold floatEff; rw [if_pos (or_inr dispNone rfl)]

theorem floatEff_none (code : Nat) (absPos : Bool) : floatEff code true absPos = 0 := rfl

theorem floatEff_static : floatEff 1 false false = 1 ∧ floatEff 2 false false = 2 ∧
    floatEff 0 false false = 0 ∧ floatEff 7 false false = 0 := ⟨rfl, rfl, rfl, rfl⟩

theorem floatEff_le (code : Nat) (dispNone absPos : Bool) : floatEff code dispNone absPos ≤ 2 := by
  unfold floatEff
  by_cases h1 : (dispNone || absPos) = true
  · rw [if_pos h1]; exact Nat.zero_le _
  · rw [if_neg h1]
    by_cases h2 : (decide (code = 1) || decide (code = 2)) = true
    · rw [if_pos h2]
      cases or_true_elim h2 with
      | inl h => rw [of_decide_eq_true h]; exact Nat.le_succ 1
      | inr h => rw [of_decide_eq_true h]; exact Nat.le_refl 2
    · rw [if_neg h2]; exact Nat.zero_le _

/-- `clear` on an inline box does nothing. -/
theorem clearEff_inline (code : Nat) : clearEff code false = 0 := rfl

theorem clearEff_block (code : Nat) (h : code ≤ 3) : clearEff code true = code := by
  unfold clearEff; rw [if_pos (and_intro rfl (decide_eq_true h))]

/-! ### Kernel bounds -/

/-- Kernel arguments are lengths of at most `Flex.freeCap` units, so the sums `float_fits` and
    `float_edge` form fit `u64`. -/
theorem sum3_fits_u64 {a b c : Nat} (ha : a ≤ Flex.freeCap) (hb : b ≤ Flex.freeCap)
    (hc : c ≤ Flex.freeCap) : a + b + c < 18446744073709551616 :=
  Nat.lt_of_le_of_lt (add3_le_mono ha hb hc) (by decide)

/-! ### Examples (units of 1/64 px) -/

/-- A request with no `clear` in the BFC's own content box. -/
def req (left : Bool) (y0 w h : Nat) : Req := ⟨left, 0, ⟨0, 0⟩, y0, w, h⟩

theorem float_examples :
    -- Three 100px x 50px left floats in a 250px BFC: the third does not fit beside the first
    -- two and drops below them, back to the left edge.
    (placeAll 16000 [req true 0 6400 3200, req true 0 6400 3200, req true 0 6400 3200]).map
      (fun f => (f.inset, f.top)) = [(0, 3200), (6400, 0), (0, 0)] ∧
    -- A 100px x 100px left float, a 100px x 50px right float, then a 100px x 30px left float:
    -- 300px do not fit in 250px, so it drops to the right float's bottom.
    (placeAll 16000 [req true 0 6400 1920, req false 0 6400 3200, req true 0 6400 6400]).map
      (fun f => (f.inset, f.top)) = [(6400, 3200), (0, 0), (0, 0)] ∧
    -- Rule 5: a 200px float drops below a first 200px float; a later 30px float laid out from
    -- y = 0 is not placed above it, though there is room beside the first.
    (placeAll 16000 [req true 0 1920 640, req true 0 12800 3200, req true 0 12800 3200]).map
      (fun f => (f.inset, f.top)) = [(12800, 3200), (0, 3200), (0, 0)] ∧
    -- `clear: left` on a right float puts it below the left float.
    (placeAll 16000 [⟨false, 1, ⟨0, 0⟩, 0, 6400, 640⟩, req true 0 6400 6400]).map
      (fun f => (f.inset, f.top)) = [(0, 6400), (0, 0)] ∧
    -- A float wider than its containing block, alone, sits at its left edge; a second left
    -- float cannot sit beside it (rule 7) and goes below it.
    (placeAll 16000 [req true 0 640 640, req true 0 19200 3200]).map
      (fun f => (f.inset, f.top)) = [(0, 3200), (0, 0)] ∧
    -- A line box beside a 100px x 100px left float: a 50px word fits in the 150px left; a
    -- 200px word does not, and the line moves below the float, to the full 250px.
    (lineY 16000 ⟨0, 0⟩ 3200 1280 0 [⟨true, 0, 0, 6400, 6400⟩],
      lineLeft 16000 ⟨0, 0⟩ 3200 1280 0 [⟨true, 0, 0, 6400, 6400⟩],
      lineAvail 16000 ⟨0, 0⟩ 3200 1280 0 [⟨true, 0, 0, 6400, 6400⟩]) = (0, 6400, 9600) ∧
    (lineY 16000 ⟨0, 0⟩ 12800 1280 0 [⟨true, 0, 0, 6400, 6400⟩],
      lineAvail 16000 ⟨0, 0⟩ 12800 1280 0 [⟨true, 0, 0, 6400, 6400⟩]) = (6400, 16000) ∧
    -- A float starting halfway down a line's height shortens it.
    lineAvail 16000 ⟨0, 0⟩ 0 1280 0 [⟨false, 0, 640, 6400, 6400⟩] = 9600 ∧
    -- A nested containing block 20px in from the left: a 100px left float of the BFC leaves
    -- it 80px of room on that side; the line starts at the float's right edge.
    lineLeft 16000 ⟨1280, 0⟩ 0 1280 0 [⟨true, 0, 0, 6400, 6400⟩] = 6400 ∧
    -- A 300px right float in a 250px BFC overflows 50px to the left.
    xOf false 16000 0 19200 = (false, 3200) ∧
    -- A 100px right float's left outer edge is at 150px.
    xOf false 16000 0 6400 = (true, 9600) := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### The kernels' field functions -/

theorem meets_fields (y h : Nat) (f : Fl) : meets y h f = meetsF y h f.top f.bottom := rfl

theorem bandOk_fields (B : Nat) (c : Cb) (need y h : Nat) (F : List Fl) :
    bandOk B c need y h F =
      okF (anyMeets y h F) (fitsF (edgeSide c true y h F) need (edgeSide c false y h F) B) := rfl

theorem sideBase_fields (c : Cb) : sideBase c true = c.a ∧ sideBase c false = c.b := ⟨rfl, rfl⟩

theorem clearY_cons (code : Nat) (f : Fl) (r : List Fl) :
    clearY code (f :: r) = clearStep code f.left (clearY code r) f.bottom := rfl

theorem findY_succ (B : Nat) (c : Cb) (need h : Nat) (F : List Fl) (n y : Nat) :
    findY B c need h F (n + 1) y =
      if okF (anyMeets y h F) (fitsF (edgeSide c true y h F) need (edgeSide c false y h F) B)
          = true then y
      else if (lowerOf y h F).1 = true then findY B c need h F n (lowerOf y h F).2 else y := rfl

end Floats

/-! ## Shaping: ligatures (GSUB 4 and 7), mark attachment (GPOS 4), one advance for measuring and painting (G2)

`src/render/font.rs` maps each character to one glyph through `cmap` and reads only pair
kerning (legacy `kern`, GPOS `kern` PairPos); it reads no GSUB and no GPOS mark lookups.
`src/render/fontbook.rs` (`advance`), `src/render/paint.rs` (`run`) and `src/pdf_out.rs` each
walk the characters again with their own loop and their own arithmetic (CSS px `f32`, device
px `f32`, 1/1000 em), and `src/layout/text.rs` and `src/layout/bidi.rs` add `letter-spacing`
once per character of the string while paint adds it once per drawn glyph. The bundled faces
(`assets/fonts`) are subset with `--layout-features=kern` and `GSUB` dropped. This section
states what the shaping code must compute, and as theorems what must never happen: a ligature
that consumes a glyph other than its components, or a skipped glyph, or anything after its last
component; a ligature matched with fewer glyphs left than it has components (a read past the
input); a source character lost or duplicated by shaping; a ligature on text no ligature
covers; an Extension lookup read as another Extension; a discretionary ligature applied by
default, or an optional ligature applied under `letter-spacing`; a lookup applied twice or out
of LookupList order; a mark whose anchor does not meet its base's anchor; mark positioning that
changes the measured width; `letter-spacing` inside a cluster; and a painted run whose pen after
the last glyph differs from its measured width.

Sources, each read as the rule it states:
* OpenType 1.9.1, GSUB, "LookupType 4: Ligature Substitution Subtable": the Coverage table
  names the first glyph of each ligature; its LigatureSet lists the Ligature tables "ordered by
  preference"; a Ligature table holds `ligatureGlyph`, `componentCount` and
  `componentGlyphIDs[componentCount - 1]`, which "start with the second component, ordered in
  writing direction". The ligature replaces the matched sequence.
* OpenType 1.9.1, GSUB "LookupType 7: Extension Substitution" and GPOS "LookupType 9: Extension
  Positioning": the subtable is read as `extensionLookupType`, which "must be set to any lookup
  type other than" the Extension type itself.
* OpenType 1.9.1, "Lookup table", `lookupFlag`: bit 1 `IGNORE_BASE_GLYPHS`, bit 2
  `IGNORE_LIGATURES`, bit 3 `IGNORE_MARKS` ("If set, skips over all combining marks"), bit 4
  `USE_MARK_FILTERING_SET` ("skips over all marks not in the mark filtering set"), and the high
  byte `MARK_ATTACHMENT_CLASS_FILTER` ("If not zero, skips over all marks of attachment type
  different from specified"); GDEF `GlyphClassDef`: 1 base, 2 ligature, 3 mark, 4 component.
  The glyphs a lookup skips stay in the string; a lookup acts on each glyph in turn, and after
  a substitution resumes at the glyph after the substituted sequence.
* OpenType 1.9.1, GPOS "LookupType 4: Mark-to-Base Attachment Positioning Subtable" (format 1):
  the MarkArray gives each covered mark its class and anchor, the BaseArray each covered base an
  anchor per class; the mark is positioned so that its anchor point meets the anchor point of
  the closest preceding base glyph (marks in between are passed over). Attachment moves the
  mark; it changes no advance.
* CSS Fonts 4, 7.1 (default features): "Required ligatures, common ligatures and contextual
  forms must be enabled by default (OpenType features: rlig, liga, clig, calt), along with
  localized forms (OpenType feature: locl), and features required for proper display of
  composed characters and marks (OpenType features: ccmp, mark, mkmk)"; 6.4,
  `font-variant-ligatures: normal`: discretionary (`dlig`) and historical (`hlig`) ligatures
  are off.
* CSS Text 3, 8.2: "letter-spacing ... specifies additional spacing between adjacent
  typographic character units"; "When the effective spacing between two characters is not zero
  (due to either justification or a non-zero value of letter-spacing), user agents should not
  apply optional ligatures."
* PDF 32000-1:2008, 9.10.3: a `ToUnicode` `bfchar` maps one character code to a UTF-16 string,
  which may hold several characters (a ligature's components).
* Chromium: HarfBuzz positions in 1/64 px (26.6), each font-unit value scaled on its own;
  `letter-spacing` disables `liga` and `clig`; FreeType `FT_MulDiv` rounds to nearest with ties
  away from zero.

Deliberate readings:
* A glyph of the string carries its glyph id and its source characters (indices into the text):
  a cmap glyph has its one character, a ligature the characters of its components in order
  (`Gl`). The PDF `ToUnicode` entry of a glyph is its source characters.
* The skip test of a lookup (`skipped`) is applied to the GDEF class the font gives: when the
  font has a `GlyphClassDef` its classes are used as they are, never resynthesized from Unicode
  (HarfBuzz). In Liberation 2.1.5 the combining marks U+0300 to U+036F are class 1 (base), so
  `IGNORE_MARKS` does not pass over them and a mark's base search stops at a preceding mark.
* A positioning lookup acts only on the glyphs it does not skip (`skipped`, from its flag and
  mark filtering set), as a substitution lookup does: a mark a MarkBasePos lookup skips is not
  attached by it. The base search itself does not depend on the lookup: it stops at the nearest
  preceding glyph that is not a mark (HarfBuzz searches with `IGNORE_MARKS` alone).
* Ligature matching starts at a glyph the lookup does not skip; each component is matched
  against the next glyph the lookup does not skip; skipped glyphs passed on the way are kept and
  follow the ligature, in order, and are not offered to the same lookup again. A `componentCount`
  of 0 is malformed: that Ligature table never matches (the parser drops it). `componentCount`
  1 replaces the first glyph alone.
* Features are those of the script `latn` (else `DFLT`), default language system. Only
  ligature subtables (GSUB type 4) are applied; other GSUB types are skipped, never misread.
  The lookups of all enabled features are applied once each, in LookupList index order. The
  language system's required feature (`requiredFeatureIndex`) is always enabled, whatever its
  tag; only its optional features are filtered by `featureOn` (`planOrder`).
* U+200C ZERO WIDTH NON-JOINER stays in the string through substitution as a glyph no lookup
  covers and none skips, so no ligature matches across it; it is removed before positioning (no
  advance, nothing drawn). U+200D ZERO WIDTH JOINER is removed before substitution, so it never
  blocks a ligature.
* Lengths are 1/64 px. Every font-unit value (advance, kerning, anchor coordinate) is scaled on
  its own to 1/64 px at size `s` (in 1/64 px per em) with `upem` units per em, rounded to
  nearest with ties away from zero (`scaleN`, `scaleS`); after that, all sums are exact. A
  signed length is a pair of naturals (`Z`, value `p - n`).
* A run is the list of shaped glyphs (`SG`): kerning before the glyph, advance, spacing after
  it, and drawing offsets. Measurement is the sum of the run's steps; painting (raster and PDF)
  walks the same run from a pen, drawing each glyph at the pen plus its kerning and offset. Both
  are computed from one shaped run, never by re-walking the characters.
* `letter-spacing` is added once after each cluster: after a glyph that is the last or is
  followed by a glyph that starts a new cluster. A glyph continues a cluster when its first
  source character is a combining mark (`Mn`, `Me`, `Mc`); a ligature is one cluster. The
  spacing after the last cluster is kept (Chromium).
* Not specified here: contextual lookups (GSUB 5 and 6, GPOS 7 and 8), MarkToMark (`mkmk`,
  GPOS 6), MarkToLigature (GPOS 5), cursive attachment, vertical text, script itemization, and
  the bounds checks of the table parser (every read is a checked `get`).

Kernels. Each decision is a loop-free kernel of `proof/extract_algebra.rs` that production
calls; `MoliProofs.lean` proves each equal to its function here. The loops (the walk of a
ligature's components, the ligature set, the string, the lookups, the base search,
the run's pen) stay in Rust and are exactly the recursions `matchComps` (`match_step_in`,
`match_step_out`), `ligAt`, `applyLookup` (`apply_cons_skip`, `apply_cons_lig`,
`apply_cons_none`), `shapeLigs`, `planOrder`, `baseOf`, `paint`, `width` and `spacing` below.
Feature tags are passed as `Feat.code`.
* `font_lookup_type(gpos: bool, lookup_type: u16, ext_type: u16) -> u16` is `effType`.
* `font_glyph_skipped(flag: u16, class: u8, mark_class: u8, in_set: bool) -> bool` is
  `skipped`.
* `font_lig_step(in_bounds: bool, skipped: bool, equal: bool) -> u8` is `ligStep`.
* `font_feature_on(code: u8, spacing_zero: bool) -> bool` is `featureOn (Feat.ofCode code)`.
* `font_scale(mag: u64, size64: u64, upem: u64) -> u64` is `scaleN` (no overflow:
  `scale_fits_u64`).
* `font_mark_base_candidate(class: u8) -> bool` is `baseCand`.
* `font_mark_attach(mark_cov: bool, has_base: bool, base_cov: bool, anchor: bool) -> bool` is
  `attaches`.
* `font_spacing_after(last: bool, next_cont: bool) -> bool` is `spAfter`.
-/

namespace Shaping

open Text (All app_assoc app_nil perm_refl perm_middle perm_append_left)

/-! ### Lookup types and lookup flags -/

/-- The Extension lookup type: 9 in GPOS, 7 in GSUB. -/
def extOf (gpos : Bool) : Nat := cond gpos 9 7

/-- The type a subtable is read as: an Extension subtable is read as its
    `extensionLookupType`; one naming the Extension type again is invalid (0, never applied). -/
def effType (gpos : Bool) (t ext : Nat) : Nat :=
  cond (Nat.beq t (extOf gpos)) (cond (Nat.beq ext (extOf gpos)) 0 ext) t

theorem effType_plain (gpos : Bool) (t ext : Nat) (h : Nat.beq t (extOf gpos) = false) :
    effType gpos t ext = t := by
  unfold effType; rw [h]; rfl

theorem beq_self : ∀ (n : Nat), Nat.beq n n = true
  | 0 => rfl
  | n + 1 => beq_self n

theorem effType_ext (gpos : Bool) (ext : Nat) (h : Nat.beq ext (extOf gpos) = false) :
    effType gpos (extOf gpos) ext = ext := by
  have hx : Nat.beq (extOf gpos) (extOf gpos) = true := beq_self (extOf gpos)
  unfold effType; rw [hx, h]; rfl

/-- An Extension is never read as an Extension: no chain of Extensions is followed. -/
theorem effType_not_ext (gpos : Bool) (t ext : Nat) :
    Nat.beq (effType gpos t ext) (extOf gpos) = false := by
  unfold effType
  cases ht : Nat.beq t (extOf gpos) with
  | false => exact ht
  | true =>
      cases he : Nat.beq ext (extOf gpos) with
      | false => exact he
      | true => cases gpos <;> rfl

/-- A GSUB ligature subtable is read directly or through an Extension. -/
theorem effType_ligature : effType false 4 0 = 4 ∧ effType false 7 4 = 4 ∧
    effType false 7 7 = 0 ∧ effType true 9 4 = 4 ∧ effType true 9 9 = 0 ∧
    effType true 4 9 = 4 := by decide

/-- Bit `k` of a lookup flag. -/
def bit (f k : Nat) : Bool := Nat.beq (f / 2 ^ k % 2) 1

/-- Whether a lookup with flag `flag` skips a glyph of GDEF class `cls`, mark attachment class
    `mac`, in the lookup's mark filtering set or not (`inSet`). -/
def skipped (flag cls mac : Nat) (inSet : Bool) : Bool :=
  cond (Nat.beq cls 1) (bit flag 1)
    (cond (Nat.beq cls 2) (bit flag 2)
      (cond (Nat.beq cls 3)
        (bit flag 3 || cond (bit flag 4) (!inSet)
          (!Nat.beq (flag / 256) 0 && !Nat.beq (flag / 256) mac))
        false))

/-- A glyph with no GDEF class (0) or class 4 (component) is never skipped. -/
theorem skipped_unclassified (flag cls mac : Nat) (inSet : Bool) (h1 : Nat.beq cls 1 = false)
    (h2 : Nat.beq cls 2 = false) (h3 : Nat.beq cls 3 = false) :
    skipped flag cls mac inSet = false := by
  unfold skipped; rw [h1, h2, h3]; rfl

theorem skipped_base (flag mac : Nat) (inSet : Bool) :
    skipped flag 1 mac inSet = bit flag 1 := rfl

theorem skipped_ligature (flag mac : Nat) (inSet : Bool) :
    skipped flag 2 mac inSet = bit flag 2 := rfl

/-- `IGNORE_MARKS` skips every mark. -/
theorem skipped_ignore_marks (flag mac : Nat) (inSet : Bool) (h : bit flag 3 = true) :
    skipped flag 3 mac inSet = true := by
  show (bit flag 3 || _) = true
  rw [h]; rfl

/-- `USE_MARK_FILTERING_SET` skips exactly the marks outside the set. -/
theorem skipped_filter_set (flag mac : Nat) (inSet : Bool) (h3 : bit flag 3 = false)
    (h4 : bit flag 4 = true) : skipped flag 3 mac inSet = !inSet := by
  show (bit flag 3 || cond (bit flag 4) _ _) = _
  rw [h3, h4]; rfl

/-- A mark attachment class filter skips exactly the marks of another class. -/
theorem skipped_attach_class (flag mac : Nat) (inSet : Bool) (h3 : bit flag 3 = false)
    (h4 : bit flag 4 = false) (hf : Nat.beq (flag / 256) 0 = false) :
    skipped flag 3 mac inSet = !Nat.beq (flag / 256) mac := by
  show (bit flag 3 || cond (bit flag 4) _ (!Nat.beq (flag / 256) 0 && _)) = _
  rw [h3, h4, hf]; rfl

/-- A lookup with flag 0 skips nothing. -/
theorem skipped_flag_zero (cls mac : Nat) (inSet : Bool) : skipped 0 cls mac inSet = false := by
  unfold skipped
  cases Nat.beq cls 1 <;> cases Nat.beq cls 2 <;> cases Nat.beq cls 3 <;> rfl

/-- The flags of the Liberation 2.1.5 lookups: 1 (right-to-left) skips nothing, 8 skips marks
    only, 7 skips bases and ligatures, 256 skips marks of another attachment class. -/
theorem skipped_liberation_flags :
    (skipped 1 1 0 false, skipped 1 2 0 false, skipped 1 3 0 false) = (false, false, false) ∧
    (skipped 8 1 0 false, skipped 8 2 0 false, skipped 8 3 0 false) = (false, false, true) ∧
    (skipped 7 1 0 false, skipped 7 2 0 false, skipped 7 3 0 false) = (true, true, false) ∧
    (skipped 256 3 1 false, skipped 256 3 2 false) = (false, true) := by decide

/-! ### Ligature matching -/

/-- A glyph of the string: its id and its source characters. -/
structure Gl where
  gid : Nat
  src : List Nat

/-- The source characters of a string of glyphs, in string order. -/
def srcOf : List Gl → List Nat
  | [] => []
  | g :: l => g.src ++ srcOf l

/-- The glyphs of `l` that pass `p`, in order. -/
def sel {α : Type} (p : α → Bool) : List α → List α
  | [] => []
  | a :: l => cond (p a) (a :: sel p l) (sel p l)

/-- One step of the component walk at a position: 0 the input has ended (fail; nothing is
    read), 1 a skipped glyph (keep it, move on), 2 the component (take it, move on), 3 a
    glyph that is neither (fail). -/
def ligStep (inBounds skip equal : Bool) : Nat :=
  cond inBounds (cond skip 1 (cond equal 2 3)) 0

/-- Matching the components `comps` (second component onward) against the glyphs after the
    first one: `some (kept, used, rest)` with the skipped glyphs passed, the glyphs taken as
    components, and the glyphs after the last component. -/
def matchComps (skip : Nat → Bool) : List Nat → List Gl → Option (List Gl × List Gl × List Gl)
  | [], gs => some ([], [], gs)
  | _ :: _, [] => none
  | c :: cs, g :: gs =>
      cond (skip g.gid)
        (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
        (cond (Nat.beq g.gid c)
          (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none)

/-- With no component left, the match is complete and consumes nothing. -/
theorem match_nil (skip : Nat → Bool) (gs : List Gl) :
    matchComps skip [] gs = some ([], [], gs) := by
  cases gs <;> rfl

/-- The walk's continuation for a step code. -/
def stepOut (code : Nat) (x : Gl) (onSkip onTake : Option (List Gl × List Gl × List Gl)) :
    Option (List Gl × List Gl × List Gl) :=
  cond (Nat.beq code 1) (Option.map (fun r => (x :: r.1, r.2.1, r.2.2)) onSkip)
    (cond (Nat.beq code 2) (Option.map (fun r => (r.1, x :: r.2.1, r.2.2)) onTake) none)

/-- The glyph at position `p`, or `d` past the end. -/
def glyphAt (d : Gl) : List Gl → Nat → Gl
  | [], _ => d
  | g :: _, 0 => g
  | _ :: l, p + 1 => glyphAt d l p

theorem drop_at (d : Gl) : ∀ (l : List Gl) (p : Nat), p < l.length →
    l.drop p = glyphAt d l p :: l.drop (p + 1)
  | [], _, h => absurd h (Nat.not_lt_zero _)
  | _ :: _, 0, _ => rfl
  | _ :: l, p + 1, h => drop_at d l p (Nat.lt_of_succ_lt_succ h)

theorem drop_past : ∀ (l : List Gl) (p : Nat), l.length ≤ p → l.drop p = []
  | [], _, _ => List.drop_nil
  | _ :: _, 0, h => absurd h (Nat.not_succ_le_zero _)
  | _ :: l, p + 1, h => drop_past l p (Nat.le_of_succ_le_succ h)

/-- The walk at an index inside the input: one step of `ligStep`. -/
theorem match_step_in (skip : Nat → Bool) (d : Gl) (c : Nat) (cs : List Nat) (l : List Gl)
    (p : Nat) (h : p < l.length) :
    matchComps skip (c :: cs) (l.drop p) =
      stepOut (ligStep true (skip (glyphAt d l p).gid) (Nat.beq (glyphAt d l p).gid c))
        (glyphAt d l p) (matchComps skip (c :: cs) (l.drop (p + 1)))
        (matchComps skip cs (l.drop (p + 1))) := by
  rw [drop_at d l p h]
  show cond (skip (glyphAt d l p).gid) _ _ = _
  cases skip (glyphAt d l p).gid with
  | true => rfl
  | false => cases Nat.beq (glyphAt d l p).gid c <;> rfl

/-- Never past the input: at an index at or past the end the step is 0 whatever was read
    there, and the match fails. -/
theorem match_step_out (skip : Nat → Bool) (c : Nat) (cs : List Nat) (l : List Gl) (p : Nat)
    (h : l.length ≤ p) (s e : Bool) :
    ligStep false s e = 0 ∧ matchComps skip (c :: cs) (l.drop p) = none := by
  rw [drop_past l p h]
  exact ⟨rfl, rfl⟩

/-- The glyph taken for a component is that component. -/
theorem ligStep_take (s e : Bool) : Nat.beq (ligStep true s e) 2 = (!s && e) := by
  cases s <;> cases e <;> rfl

/-- A skipped glyph is never taken for a component, a glyph that is not skipped is never
    passed over. -/
theorem ligStep_skip (s e : Bool) : Nat.beq (ligStep true s e) 1 = s := by
  cases s <;> cases e <;> rfl

/-- The last element of a list, if any, passes `q`. -/
def EndsWith (q : Gl → Prop) (pre : List Gl) : Prop :=
  ∃ a x, pre = a ++ [x] ∧ q x

/-- A match replaces exactly its component sequence: the glyphs it consumes are `pre` (with
    `gs = pre ++ rest`), the components it takes are the glyphs of `pre` the lookup does not
    skip, and they are the components in order; the glyphs it passes are the skipped glyphs of
    `pre`; and `pre` ends at the last component (with no component, `pre` is empty). -/
theorem match_replaces (skip : Nat → Bool) :
    ∀ (comps : List Nat) (gs kept used rest : List Gl),
      matchComps skip comps gs = some (kept, used, rest) →
      ∃ pre, gs = pre ++ rest ∧ sel (fun g => skip g.gid) pre = kept ∧
        sel (fun g => !skip g.gid) pre = used ∧ used.map Gl.gid = comps ∧
        ((comps = [] ∧ pre = []) ∨ EndsWith (fun x => skip x.gid = false) pre)
  | [], gs, kept, used, rest, h => by
      rw [match_nil] at h
      cases h
      exact ⟨[], rfl, rfl, rfl, rfl, Or.inl ⟨rfl, rfl⟩⟩
  | _ :: _, [], _, _, _, h => by cases h
  | c :: cs, g :: gs, kept, used, rest, h => by
      have hu : matchComps skip (c :: cs) (g :: gs) =
          cond (skip g.gid)
            (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
            (cond (Nat.beq g.gid c)
              (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none) :=
        rfl
      rw [hu] at h
      cases hs : skip g.gid with
      | true =>
          rw [hs] at h
          cases hm : matchComps skip (c :: cs) gs with
          | none => rw [hm] at h; cases h
          | some r =>
              rw [hm] at h
              obtain ⟨k, u, r'⟩ := r
              cases h
              obtain ⟨pre, hg, hk, hus, hc, he⟩ := match_replaces skip (c :: cs) gs k u r' hm
              refine ⟨g :: pre, ?_, ?_, ?_, hc, ?_⟩
              · rw [hg]; rfl
              · show cond (skip g.gid) _ _ = _
                rw [hs, hk]; rfl
              · show cond (!skip g.gid) _ _ = _
                rw [hs, hus]; rfl
              · cases he with
                | inl hn => cases hn.1
                | inr he =>
                    obtain ⟨a, x, hp, hx⟩ := he
                    exact Or.inr ⟨g :: a, x, by rw [hp]; rfl, hx⟩
      | false =>
          rw [hs] at h
          cases hb : Nat.beq g.gid c with
          | false => rw [hb] at h; cases h
          | true =>
              rw [hb] at h
              cases hm : matchComps skip cs gs with
              | none => rw [hm] at h; cases h
              | some r =>
                  rw [hm] at h
                  obtain ⟨k, u, r'⟩ := r
                  cases h
                  obtain ⟨pre, hg, hk, hus, hc, he⟩ := match_replaces skip cs gs k u r' hm
                  refine ⟨g :: pre, ?_, ?_, ?_, ?_, ?_⟩
                  · rw [hg]; rfl
                  · show cond (skip g.gid) _ _ = _
                    rw [hs, hk]; rfl
                  · show cond (!skip g.gid) _ _ = _
                    rw [hs, hus]; rfl
                  · show g.gid :: u.map Gl.gid = c :: cs
                    rw [Nat.eq_of_beq_eq_true hb, hc]
                  · cases he with
                    | inl hn =>
                        rw [hn.2]
                        exact Or.inr ⟨[], g, rfl, hs⟩
                    | inr he =>
                        obtain ⟨a, x, hp, hx⟩ := he
                        exact Or.inr ⟨g :: a, x, by rw [hp]; rfl, hx⟩

/-- The glyphs of `gs` the lookup does not skip. -/
def live (skip : Nat → Bool) (gs : List Gl) : Nat := (sel (fun g => !skip g.gid) gs).length

theorem live_skip (skip : Nat → Bool) (g : Gl) (gs : List Gl) (h : skip g.gid = true) :
    live skip (g :: gs) = live skip gs := by
  unfold live
  show (cond (!skip g.gid) (g :: sel (fun x => !skip x.gid) gs)
    (sel (fun x => !skip x.gid) gs)).length = _
  rw [h]; rfl

theorem live_take (skip : Nat → Bool) (g : Gl) (gs : List Gl) (h : skip g.gid = false) :
    live skip (g :: gs) = live skip gs + 1 := by
  unfold live
  show (cond (!skip g.gid) (g :: sel (fun x => !skip x.gid) gs)
    (sel (fun x => !skip x.gid) gs)).length = _
  rw [h]; rfl

/-- A match needs a glyph for every component. -/
theorem match_needs (skip : Nat → Bool) :
    ∀ (comps : List Nat) (gs : List Gl) (r : List Gl × List Gl × List Gl),
      matchComps skip comps gs = some r → comps.length ≤ live skip gs
  | [], _, _, _ => Nat.zero_le _
  | _ :: _, [], _, h => by cases h
  | c :: cs, g :: gs, r, h => by
      have hu : matchComps skip (c :: cs) (g :: gs) =
          cond (skip g.gid)
            (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
            (cond (Nat.beq g.gid c)
              (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none) :=
        rfl
      rw [hu] at h
      cases hs : skip g.gid with
      | true =>
          rw [hs] at h
          cases hm : matchComps skip (c :: cs) gs with
          | none => rw [hm] at h; cases h
          | some r' =>
              have ih := match_needs skip (c :: cs) gs r' hm
              rw [live_skip skip g gs hs]
              exact ih
      | false =>
          rw [hs] at h
          cases hb : Nat.beq g.gid c with
          | false => rw [hb] at h; cases h
          | true =>
              rw [hb] at h
              cases hm : matchComps skip cs gs with
              | none => rw [hm] at h; cases h
              | some r' =>
                  have ih := match_needs skip cs gs r' hm
                  rw [live_take skip g gs hs]
                  exact Nat.succ_le_succ ih

/-- Never past the input: with fewer glyphs left than components, nothing matches. -/
theorem match_short (skip : Nat → Bool) (comps : List Nat) (gs : List Gl)
    (h : live skip gs < comps.length) : matchComps skip comps gs = none := by
  cases hm : matchComps skip comps gs with
  | none => rfl
  | some r => exact absurd (match_needs skip comps gs r hm) (Nat.not_le_of_gt h)

theorem len_app {α : Type} : ∀ (a b : List α), (a ++ b).length = a.length + b.length
  | [], b => (Nat.zero_add b.length).symm
  | _ :: a, b => by
      show (a ++ b).length + 1 = a.length + 1 + b.length
      rw [len_app a b, Nat.add_right_comm]

/-- A match passes, takes or leaves every glyph exactly once. -/
theorem match_length (skip : Nat → Bool) :
    ∀ (comps : List Nat) (gs kept used rest : List Gl),
      matchComps skip comps gs = some (kept, used, rest) →
      kept.length + (used.length + rest.length) = gs.length
  | [], gs, kept, used, rest, h => by
      rw [match_nil] at h
      cases h
      show 0 + (0 + gs.length) = gs.length
      rw [Nat.zero_add, Nat.zero_add]
  | _ :: _, [], _, _, _, h => by cases h
  | c :: cs, g :: gs, kept, used, rest, h => by
      have hu : matchComps skip (c :: cs) (g :: gs) =
          cond (skip g.gid)
            (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
            (cond (Nat.beq g.gid c)
              (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none) :=
        rfl
      rw [hu] at h
      cases hs : skip g.gid with
      | true =>
          rw [hs] at h
          cases hm : matchComps skip (c :: cs) gs with
          | none => rw [hm] at h; cases h
          | some r =>
              rw [hm] at h
              obtain ⟨k, u, r'⟩ := r
              cases h
              have ih := match_length skip (c :: cs) gs k u r' hm
              show k.length + 1 + (u.length + r'.length) = gs.length + 1
              rw [Nat.add_right_comm, ih]
      | false =>
          rw [hs] at h
          cases hb : Nat.beq g.gid c with
          | false => rw [hb] at h; cases h
          | true =>
              rw [hb] at h
              cases hm : matchComps skip cs gs with
              | none => rw [hm] at h; cases h
              | some r =>
                  rw [hm] at h
                  obtain ⟨k, u, r'⟩ := r
                  cases h
                  have ih := match_length skip cs gs k u r' hm
                  show k.length + (u.length + 1 + r'.length) = gs.length + 1
                  rw [Nat.add_right_comm u.length, ← Nat.add_assoc, ← Nat.add_assoc,
                    Nat.add_assoc k.length, ih]

theorem perm_app_middle {α : Type} (b : List α) :
    ∀ (a c : List α), List.Perm (a ++ (b ++ c)) (b ++ (a ++ c))
  | [], _ => perm_refl _
  | x :: a, c => .trans (.cons x (perm_app_middle b a c)) (perm_middle x b (a ++ c))

theorem srcOf_app : ∀ (a b : List Gl), srcOf (a ++ b) = srcOf a ++ srcOf b
  | [], _ => rfl
  | g :: a, b => by
      show g.src ++ srcOf (a ++ b) = (g.src ++ srcOf a) ++ srcOf b
      rw [srcOf_app a b, app_assoc]

/-- A match keeps every source character: what it takes, passes and leaves is the input. -/
theorem match_perm (skip : Nat → Bool) :
    ∀ (comps : List Nat) (gs kept used rest : List Gl),
      matchComps skip comps gs = some (kept, used, rest) →
      List.Perm (srcOf used ++ (srcOf kept ++ srcOf rest)) (srcOf gs)
  | [], gs, kept, used, rest, h => by
      rw [match_nil] at h
      cases h
      exact perm_refl _
  | _ :: _, [], _, _, _, h => by cases h
  | c :: cs, g :: gs, kept, used, rest, h => by
      have hu : matchComps skip (c :: cs) (g :: gs) =
          cond (skip g.gid)
            (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
            (cond (Nat.beq g.gid c)
              (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none) :=
        rfl
      rw [hu] at h
      cases hs : skip g.gid with
      | true =>
          rw [hs] at h
          cases hm : matchComps skip (c :: cs) gs with
          | none => rw [hm] at h; cases h
          | some r =>
              rw [hm] at h
              obtain ⟨k, u, r'⟩ := r
              cases h
              have ih := match_perm skip (c :: cs) gs k u r' hm
              show List.Perm (srcOf u ++ ((g.src ++ srcOf k) ++ srcOf r')) (g.src ++ srcOf gs)
              rw [app_assoc]
              exact .trans (perm_app_middle g.src (srcOf u) _) (perm_append_left ih g.src)
      | false =>
          rw [hs] at h
          cases hb : Nat.beq g.gid c with
          | false => rw [hb] at h; cases h
          | true =>
              rw [hb] at h
              cases hm : matchComps skip cs gs with
              | none => rw [hm] at h; cases h
              | some r =>
                  rw [hm] at h
                  obtain ⟨k, u, r'⟩ := r
                  cases h
                  have ih := match_perm skip cs gs k u r' hm
                  show List.Perm ((g.src ++ srcOf u) ++ (srcOf k ++ srcOf r')) (g.src ++ srcOf gs)
                  rw [app_assoc]
                  exact perm_append_left ih g.src

/-- With no skipped glyph, a match passes nothing and keeps the source order. -/
theorem match_ordered (skip : Nat → Bool) :
    ∀ (comps : List Nat) (gs kept used rest : List Gl),
      All (fun g => skip g.gid = false) gs →
      matchComps skip comps gs = some (kept, used, rest) →
      kept = [] ∧ srcOf used ++ srcOf rest = srcOf gs ∧ All (fun g => skip g.gid = false) rest
  | [], gs, kept, used, rest, ha, h => by
      rw [match_nil] at h
      cases h
      exact ⟨rfl, rfl, ha⟩
  | _ :: _, [], _, _, _, _, h => by cases h
  | c :: cs, g :: gs, kept, used, rest, ⟨hg, ha⟩, h => by
      have hu : matchComps skip (c :: cs) (g :: gs) =
          cond (skip g.gid)
            (Option.map (fun r => (g :: r.1, r.2.1, r.2.2)) (matchComps skip (c :: cs) gs))
            (cond (Nat.beq g.gid c)
              (Option.map (fun r => (r.1, g :: r.2.1, r.2.2)) (matchComps skip cs gs)) none) :=
        rfl
      rw [hu, hg] at h
      cases hb : Nat.beq g.gid c with
      | false => rw [hb] at h; cases h
      | true =>
          rw [hb] at h
          cases hm : matchComps skip cs gs with
          | none => rw [hm] at h; cases h
          | some r =>
              rw [hm] at h
              obtain ⟨k, u, r'⟩ := r
              cases h
              obtain ⟨hk, hs, hr⟩ := match_ordered skip cs gs k u r' ha hm
              refine ⟨hk, ?_, hr⟩
              show (g.src ++ srcOf u) ++ srcOf r' = g.src ++ srcOf gs
              rw [app_assoc, hs]

/-- The ligature set of the glyph `g` (its `(ligatureGlyph, components)` in preference order)
    tried at `g`, followed by `gs`: the first that matches, as the ligature glyph (with the
    source characters of `g` and of its components), the glyphs passed, and the rest. -/
def ligAt (skip : Nat → Bool) (g : Gl) (gs : List Gl) :
    List (Nat × List Nat) → Option (Gl × List Gl × List Gl)
  | [] => none
  | e :: more =>
      (matchComps skip e.2 gs).elim (ligAt skip g gs more)
        (fun r => some (⟨e.1, g.src ++ srcOf r.2.1⟩, r.1, r.2.2))

/-- The ligature used is the first of the set, in preference order, whose components match. -/
theorem ligAt_first (skip : Nat → Bool) (g : Gl) (gs : List Gl) :
    ∀ (set : List (Nat × List Nat)) (l : Gl) (kept rest : List Gl),
      ligAt skip g gs set = some (l, kept, rest) →
      ∃ before e after used, set = before ++ e :: after ∧
        All (fun e' => matchComps skip e'.2 gs = none) before ∧
        matchComps skip e.2 gs = some (kept, used, rest) ∧ l.gid = e.1 ∧
        l.src = g.src ++ srcOf used
  | [], _, _, _, h => by cases h
  | e :: more, l, kept, rest, h => by
      have hu : ligAt skip g gs (e :: more) = (matchComps skip e.2 gs).elim
          (ligAt skip g gs more) (fun r => some (⟨e.1, g.src ++ srcOf r.2.1⟩, r.1, r.2.2)) := rfl
      rw [hu] at h
      cases hm : matchComps skip e.2 gs with
      | none =>
          rw [hm] at h
          obtain ⟨b, e', a, u, hs, hb, he, hl, hsrc⟩ := ligAt_first skip g gs more l kept rest h
          exact ⟨e :: b, e', a, u, by rw [hs]; rfl, ⟨hm, hb⟩, he, hl, hsrc⟩
      | some r =>
          rw [hm] at h
          obtain ⟨k, u, r'⟩ := r
          cases h
          exact ⟨[], e, more, u, rfl, True.intro, hm, rfl, rfl⟩

/-- No ligature is used only when none of the set matches. -/
theorem ligAt_none (skip : Nat → Bool) (g : Gl) (gs : List Gl) :
    ∀ (set : List (Nat × List Nat)), ligAt skip g gs set = none →
      All (fun e => matchComps skip e.2 gs = none) set
  | [], _ => True.intro
  | e :: more, h => by
      have hu : ligAt skip g gs (e :: more) = (matchComps skip e.2 gs).elim
          (ligAt skip g gs more) (fun r => some (⟨e.1, g.src ++ srcOf r.2.1⟩, r.1, r.2.2)) := rfl
      rw [hu] at h
      cases hm : matchComps skip e.2 gs with
      | none =>
          rw [hm] at h
          exact ⟨hm, ligAt_none skip g gs more h⟩
      | some r => rw [hm] at h; cases h

/-! ### Applying a ligature lookup to a string -/

/-- One lookup over the string, left to right, with `n` steps of fuel: a skipped glyph is
    passed; at any other glyph its ligature set is tried; a ligature is followed by the glyphs
    it passed and the walk resumes after its last component. -/
def applyN (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    Nat → List Gl → List Gl
  | 0, gs => gs
  | _ + 1, [] => []
  | n + 1, g :: gs =>
      cond (skip g.gid) (g :: applyN skip set n gs)
        ((ligAt skip g gs (set g.gid)).elim (g :: applyN skip set n gs)
          (fun o => o.1 :: (o.2.1 ++ applyN skip set n o.2.2)))

/-- One lookup over the whole string. -/
def applyLookup (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) (gs : List Gl) :
    List Gl :=
  applyN skip set gs.length gs

theorem ligAt_rest_le (skip : Nat → Bool) (g : Gl) (gs : List Gl)
    (set : List (Nat × List Nat)) (l : Gl) (kept rest : List Gl)
    (h : ligAt skip g gs set = some (l, kept, rest)) : rest.length ≤ gs.length := by
  obtain ⟨_, e, _, u, _, _, hm, _, _⟩ := ligAt_first skip g gs set l kept rest h
  have hl := match_length skip e.2 gs kept u rest hm
  rw [← hl]
  exact Nat.le_trans (Nat.le_add_left rest.length u.length) (Nat.le_add_left _ kept.length)

/-- Fuel beyond the string's length changes nothing: `applyLookup` is the loop. -/
theorem applyN_fuel (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    ∀ (n m : Nat) (gs : List Gl), gs.length ≤ n → gs.length ≤ m →
      applyN skip set n gs = applyN skip set m gs
  | 0, m, [], _, _ => by cases m <;> rfl
  | 0, _, _ :: _, h, _ => absurd h (Nat.not_succ_le_zero _)
  | _ + 1, 0, [], _, _ => rfl
  | _ + 1, 0, _ :: _, _, h => absurd h (Nat.not_succ_le_zero _)
  | _ + 1, _ + 1, [], _, _ => rfl
  | n + 1, m + 1, g :: gs, hn, hm => by
      have hn' : gs.length ≤ n := Nat.le_of_succ_le_succ hn
      have hm' : gs.length ≤ m := Nat.le_of_succ_le_succ hm
      show cond (skip g.gid) _ _ = cond (skip g.gid) _ _
      cases skip g.gid with
      | true =>
          show g :: applyN skip set n gs = g :: applyN skip set m gs
          rw [applyN_fuel skip set n m gs hn' hm']
      | false =>
          show Option.elim _ _ _ = Option.elim _ _ _
          cases hl : ligAt skip g gs (set g.gid) with
          | none =>
              show g :: applyN skip set n gs = g :: applyN skip set m gs
              rw [applyN_fuel skip set n m gs hn' hm']
          | some o =>
              obtain ⟨l, k, r⟩ := o
              have hr := ligAt_rest_le skip g gs (set g.gid) l k r hl
              show l :: (k ++ applyN skip set n r) = l :: (k ++ applyN skip set m r)
              rw [applyN_fuel skip set n m r (Nat.le_trans hr hn') (Nat.le_trans hr hm')]

theorem applyLookup_fuel (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) (n : Nat)
    (gs : List Gl) (h : gs.length ≤ n) : applyN skip set n gs = applyLookup skip set gs :=
  applyN_fuel skip set n gs.length gs h (Nat.le_refl _)

/-- The loop at a glyph the lookup skips: the glyph is passed. -/
theorem apply_cons_skip (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) (g : Gl)
    (gs : List Gl) (h : skip g.gid = true) :
    applyLookup skip set (g :: gs) = g :: applyLookup skip set gs := by
  show cond (skip g.gid) _ _ = _
  rw [h]
  show g :: applyN skip set gs.length gs = _
  rfl

/-- The loop at a glyph where no ligature of its set matches: the glyph is kept. -/
theorem apply_cons_none (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) (g : Gl)
    (gs : List Gl) (h : skip g.gid = false) (hl : ligAt skip g gs (set g.gid) = none) :
    applyLookup skip set (g :: gs) = g :: applyLookup skip set gs := by
  show cond (skip g.gid) _ _ = _
  rw [h]
  show Option.elim _ _ _ = _
  rw [hl]
  rfl

/-- The loop at a glyph where a ligature matches: the ligature, the glyphs it passed, and the
    loop resumed after its last component. -/
theorem apply_cons_lig (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) (g : Gl)
    (gs : List Gl) (l : Gl) (kept rest : List Gl) (h : skip g.gid = false)
    (hl : ligAt skip g gs (set g.gid) = some (l, kept, rest)) :
    applyLookup skip set (g :: gs) = l :: (kept ++ applyLookup skip set rest) := by
  show cond (skip g.gid) _ _ = _
  rw [h]
  show Option.elim _ _ _ = _
  rw [hl]
  show l :: (kept ++ applyN skip set gs.length rest) = _
  rw [applyLookup_fuel skip set gs.length rest (ligAt_rest_le skip g gs _ l kept rest hl)]

/-- A lookup loses and duplicates no source character. -/
theorem applyN_perm (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    ∀ (n : Nat) (gs : List Gl), List.Perm (srcOf (applyN skip set n gs)) (srcOf gs)
  | 0, _ => perm_refl _
  | _ + 1, [] => .nil
  | n + 1, g :: gs => by
      show List.Perm (srcOf (cond (skip g.gid) _ _)) _
      cases skip g.gid with
      | true => exact perm_append_left (applyN_perm skip set n gs) g.src
      | false =>
          show List.Perm (srcOf (Option.elim _ _ _)) _
          cases hl : ligAt skip g gs (set g.gid) with
          | none => exact perm_append_left (applyN_perm skip set n gs) g.src
          | some o =>
              obtain ⟨l, k, r⟩ := o
              obtain ⟨_, e, _, u, _, _, hm, _, hsrc⟩ := ligAt_first skip g gs _ l k r hl
              show List.Perm (l.src ++ srcOf (k ++ applyN skip set n r)) (g.src ++ srcOf gs)
              rw [hsrc, srcOf_app, app_assoc]
              apply perm_append_left _ g.src
              have hp := match_perm skip e.2 gs k u r hm
              apply List.Perm.trans _ hp
              apply perm_append_left _ (srcOf u)
              apply perm_append_left _ (srcOf k)
              exact applyN_perm skip set n r

/-- A lookup never adds a glyph. -/
theorem applyN_length (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    ∀ (n : Nat) (gs : List Gl), (applyN skip set n gs).length ≤ gs.length
  | 0, _ => Nat.le_refl _
  | _ + 1, [] => Nat.le_refl _
  | n + 1, g :: gs => by
      show List.length (cond (skip g.gid) _ _) ≤ _
      cases skip g.gid with
      | true => exact Nat.succ_le_succ (applyN_length skip set n gs)
      | false =>
          show List.length (Option.elim _ _ _) ≤ _
          cases hl : ligAt skip g gs (set g.gid) with
          | none => exact Nat.succ_le_succ (applyN_length skip set n gs)
          | some o =>
              obtain ⟨l, k, r⟩ := o
              obtain ⟨_, e, _, u, _, _, hm, _, _⟩ := ligAt_first skip g gs _ l k r hl
              have hlen := match_length skip e.2 gs k u r hm
              show (k ++ applyN skip set n r).length + 1 ≤ gs.length + 1
              apply Nat.succ_le_succ
              rw [len_app, ← hlen]
              apply Nat.add_le_add_left
              exact Nat.le_trans (applyN_length skip set n r) (Nat.le_add_left _ _)

/-- On text whose glyphs start no ligature, a lookup changes nothing. -/
theorem applyN_uncovered (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    ∀ (n : Nat) (gs : List Gl), All (fun g => set g.gid = []) gs → applyN skip set n gs = gs
  | 0, _, _ => rfl
  | _ + 1, [], _ => rfl
  | n + 1, g :: gs, ⟨hg, ha⟩ => by
      show cond (skip g.gid) _ _ = _
      cases skip g.gid with
      | true =>
          show g :: applyN skip set n gs = _
          rw [applyN_uncovered skip set n gs ha]
      | false =>
          show Option.elim (ligAt skip g gs (set g.gid)) _ _ = _
          rw [hg]
          show g :: applyN skip set n gs = _
          rw [applyN_uncovered skip set n gs ha]

/-- With no glyph skipped, a lookup keeps the source characters in text order: the
    concatenated `ToUnicode` strings of the glyphs are the text. -/
theorem applyN_ordered (skip : Nat → Bool) (set : Nat → List (Nat × List Nat)) :
    ∀ (n : Nat) (gs : List Gl), All (fun g => skip g.gid = false) gs →
      srcOf (applyN skip set n gs) = srcOf gs
  | 0, _, _ => rfl
  | _ + 1, [], _ => rfl
  | n + 1, g :: gs, ⟨hg, ha⟩ => by
      show srcOf (cond (skip g.gid) _ _) = _
      rw [hg]
      show srcOf (Option.elim _ _ _) = _
      cases hl : ligAt skip g gs (set g.gid) with
      | none =>
          show g.src ++ srcOf (applyN skip set n gs) = _
          rw [applyN_ordered skip set n gs ha]
          rfl
      | some o =>
          obtain ⟨l, k, r⟩ := o
          obtain ⟨_, e, _, u, _, _, hm, _, hsrc⟩ := ligAt_first skip g gs _ l k r hl
          obtain ⟨hk, hs, hr⟩ := match_ordered skip e.2 gs k u r ha hm
          show l.src ++ srcOf (k ++ applyN skip set n r) = g.src ++ srcOf gs
          rw [hk, hsrc]
          show (g.src ++ srcOf u) ++ srcOf (applyN skip set n r) = _
          rw [applyN_ordered skip set n r hr, app_assoc, hs]

/-! ### The lookups of a run -/

/-- A ligature lookup: its skip test (from its flag and the font's GDEF) and its ligature sets
    by first glyph (empty for an uncovered glyph). -/
structure LigLookup where
  skip : Nat → Bool
  set : Nat → List (Nat × List Nat)

/-- The lookups in order, each over the whole string before the next. -/
def shapeLigs : List LigLookup → List Gl → List Gl
  | [], gs => gs
  | l :: ls, gs => shapeLigs ls (applyLookup l.skip l.set gs)

/-- The glyphs of the text before substitution: one per character, in text order. -/
def seed (cmap : Nat → Nat) (i : Nat) : List Nat → List Gl
  | [] => []
  | c :: cs => ⟨cmap c, [i]⟩ :: seed cmap (i + 1) cs

/-- The indices `i, i + 1, ..., i + n - 1`. -/
def idxs (i : Nat) : Nat → List Nat
  | 0 => []
  | n + 1 => i :: idxs (i + 1) n

theorem seed_src (cmap : Nat → Nat) : ∀ (i : Nat) (cs : List Nat),
    srcOf (seed cmap i cs) = idxs i cs.length
  | _, [] => rfl
  | i, _ :: cs => by
      show [i] ++ srcOf (seed cmap (i + 1) cs) = i :: idxs (i + 1) cs.length
      rw [seed_src cmap (i + 1) cs]
      rfl

theorem shapeLigs_perm : ∀ (ls : List LigLookup) (gs : List Gl),
    List.Perm (srcOf (shapeLigs ls gs)) (srcOf gs)
  | [], _ => perm_refl _
  | l :: ls, gs => .trans (shapeLigs_perm ls _) (applyN_perm l.skip l.set gs.length gs)

/-- Shaping draws every character of the text exactly once: the source characters of the
    shaped glyphs are the text's indices, rearranged at most around skipped glyphs. -/
theorem shaping_keeps_every_character (ls : List LigLookup) (cmap : Nat → Nat)
    (cs : List Nat) : List.Perm (srcOf (shapeLigs ls (seed cmap 0 cs))) (idxs 0 cs.length) := by
  have h := shapeLigs_perm ls (seed cmap 0 cs)
  rw [seed_src] at h
  exact h

theorem shapeLigs_length : ∀ (ls : List LigLookup) (gs : List Gl),
    (shapeLigs ls gs).length ≤ gs.length
  | [], _ => Nat.le_refl _
  | l :: ls, gs => Nat.le_trans (shapeLigs_length ls _) (applyN_length l.skip l.set _ gs)

/-- Lookups that skip nothing (flag 0, as the Liberation tone-letter `ccmp` lookup) keep the
    text order. -/
theorem shapeLigs_ordered : ∀ (ls : List LigLookup) (gs : List Gl),
    All (fun l => ∀ x, l.skip x = false) ls → srcOf (shapeLigs ls gs) = srcOf gs
  | [], _, _ => rfl
  | l :: ls, gs, ⟨hl, ha⟩ => by
      show srcOf (shapeLigs ls (applyLookup l.skip l.set gs)) = _
      rw [shapeLigs_ordered ls _ ha]
      exact applyN_ordered l.skip l.set gs.length gs (Text.all_of_mem gs (fun g _ => hl g.gid))

/-- Text no lookup covers is not changed by shaping (all Latin text in the bundled faces). -/
theorem shapeLigs_uncovered : ∀ (ls : List LigLookup) (gs : List Gl),
    All (fun l => ∀ x, l.set x = []) ls → shapeLigs ls gs = gs
  | [], _, _ => rfl
  | l :: ls, gs, ⟨hl, ha⟩ => by
      show shapeLigs ls (applyN l.skip l.set gs.length gs) = _
      rw [applyN_uncovered l.skip l.set gs.length gs (Text.all_of_mem gs (fun g _ => hl g.gid))]
      exact shapeLigs_uncovered ls gs ha

/-! ### Features and lookup order -/

/-- The feature tags the shaper distinguishes; `other` is every other tag. -/
inductive Feat where
  | ccmp | locl | rlig | liga | clig | calt | dlig | hlig | kern | mark | mkmk | other
  deriving DecidableEq

def Feat.code : Feat → Nat
  | .ccmp => 0 | .locl => 1 | .rlig => 2 | .liga => 3 | .clig => 4 | .calt => 5
  | .dlig => 6 | .hlig => 7 | .kern => 8 | .mark => 9 | .mkmk => 10 | .other => 11

def Feat.ofCode : Nat → Feat
  | 0 => .ccmp | 1 => .locl | 2 => .rlig | 3 => .liga | 4 => .clig | 5 => .calt
  | 6 => .dlig | 7 => .hlig | 8 => .kern | 9 => .mark | 10 => .mkmk | _ => .other

theorem Feat.ofCode_code (f : Feat) : Feat.ofCode f.code = f := by cases f <;> rfl

/-- Whether a feature is on for a run with `letter-spacing` zero (`z`) or not (CSS Fonts 4
    7.1 and 6.4, CSS Text 3 8.2). -/
def featureOn : Feat → Bool → Bool
  | .ccmp, _ | .locl, _ | .rlig, _ | .calt, _ => true
  | .liga, z | .clig, z => z
  | .kern, _ | .mark, _ | .mkmk, _ => true
  | .dlig, _ | .hlig, _ | .other, _ => false

/-- Required ligatures, composition and marks are always on. -/
theorem feature_required (z : Bool) : featureOn .ccmp z = true ∧ featureOn .rlig z = true ∧
    featureOn .locl z = true ∧ featureOn .mark z = true ∧ featureOn .mkmk z = true :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

/-- Discretionary and historical ligatures are never on by default (`dlig` of Liberation, the
    Hebrew alef-lamed ligature, is not applied). -/
theorem feature_dlig_off (z : Bool) : featureOn .dlig z = false ∧ featureOn .hlig z = false :=
  ⟨rfl, rfl⟩

/-- Optional ligatures are on exactly when the spacing is zero. -/
theorem feature_optional_spacing (z : Bool) :
    featureOn .liga z = z ∧ featureOn .clig z = z := ⟨rfl, rfl⟩

/-- Tags the shaper does not know (`subs`, `sups`, `smcp`, ...) are off. -/
theorem feature_other_off (z : Bool) : featureOn .other z = false := rfl

/-- `ls` sorted ascending without repeats. -/
def Asc : List Nat → Prop
  | [] => True
  | x :: l => (∀ y, y ∈ l → x < y) ∧ Asc l

/-- Insertion into an ascending list, keeping one copy. -/
def insertS (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: l => cond (Nat.blt x y) (x :: y :: l) (cond (Nat.beq x y) (y :: l) (y :: insertS x l))

theorem mem_insertS (x : Nat) : ∀ (l : List Nat) (z : Nat), z ∈ insertS x l → z = x ∨ z ∈ l
  | [], z, h => by
      cases h with
      | head => exact Or.inl rfl
      | tail _ h => cases h
  | y :: l, z, h => by
      revert h
      show z ∈ cond (Nat.blt x y) _ _ → _
      cases Nat.blt x y with
      | true =>
          intro h
          cases h with
          | head => exact Or.inl rfl
          | tail _ h => exact Or.inr h
      | false =>
          show z ∈ cond (Nat.beq x y) _ _ → _
          cases Nat.beq x y with
          | true => exact Or.inr
          | false =>
              intro h
              cases h with
              | head => exact Or.inr (.head l)
              | tail _ h =>
                  cases mem_insertS x l z h with
                  | inl he => exact Or.inl he
                  | inr hl => exact Or.inr (.tail y hl)

theorem insertS_mem (x : Nat) : ∀ (l : List Nat) (z : Nat), (z = x ∨ z ∈ l) → z ∈ insertS x l
  | [], z, h => by
      cases h with
      | inl he => rw [he]; exact .head []
      | inr hl => cases hl
  | y :: l, z, h => by
      show z ∈ cond (Nat.blt x y) _ _
      cases Nat.blt x y with
      | true =>
          cases h with
          | inl he => rw [he]; exact .head _
          | inr hl => exact .tail x hl
      | false =>
          show z ∈ cond (Nat.beq x y) _ _
          cases hb : Nat.beq x y with
          | true =>
              cases h with
              | inl he => rw [he, Nat.eq_of_beq_eq_true hb]; exact .head l
              | inr hl => exact hl
          | false =>
              cases h with
              | inl he => exact .tail y (insertS_mem x l z (Or.inl he))
              | inr hl =>
                  cases hl with
                  | head => exact .head _
                  | tail _ hl => exact .tail y (insertS_mem x l z (Or.inr hl))

theorem lt_of_blt_false_beq_false {x y : Nat} (h1 : Nat.blt x y = false)
    (h2 : Nat.beq x y = false) : y < x := by
  apply Nat.lt_of_not_le
  intro hle
  cases Nat.eq_or_lt_of_le hle with
  | inl he => rw [he, beq_self] at h2; cases h2
  | inr hlt =>
      have : Nat.blt x y = true := Nat.ble_eq_true_of_le hlt
      rw [h1] at this
      cases this

theorem insertS_asc (x : Nat) : ∀ (l : List Nat), Asc l → Asc (insertS x l)
  | [], _ => ⟨fun _ h => (by cases h), True.intro⟩
  | y :: l, ⟨hy, hl⟩ => by
      show Asc (cond (Nat.blt x y) _ _)
      cases hb : Nat.blt x y with
      | true =>
          have hxy : x < y := Nat.le_of_ble_eq_true hb
          refine ⟨fun z hz => ?_, hy, hl⟩
          cases hz with
          | head => exact hxy
          | tail _ hz => exact Nat.lt_trans hxy (hy z hz)
      | false =>
          show Asc (cond (Nat.beq x y) _ _)
          cases he : Nat.beq x y with
          | true => exact ⟨hy, hl⟩
          | false =>
              have hyx : y < x := lt_of_blt_false_beq_false hb he
              refine ⟨fun z hz => ?_, insertS_asc x l hl⟩
              cases mem_insertS x l z hz with
              | inl hzx => rw [hzx]; exact hyx
              | inr hzl => exact hy z hzl

/-- Inserting the lookups of one feature. -/
def insertAll : List Nat → List Nat → List Nat
  | [], acc => acc
  | x :: xs, acc => insertAll xs (insertS x acc)

/-- The lookups of the enabled features, collected in LookupList index order. -/
def collect (z : Bool) : List (Feat × List Nat) → List Nat → List Nat
  | [], acc => acc
  | f :: fs, acc => collect z fs (cond (featureOn f.1 z) (insertAll f.2 acc) acc)

/-- The lookups a run applies, given its script's features and their lookup indices. -/
def lookupOrder (z : Bool) (fs : List (Feat × List Nat)) : List Nat := collect z fs []

theorem insertAll_asc : ∀ (xs acc : List Nat), Asc acc → Asc (insertAll xs acc)
  | [], _, h => h
  | x :: xs, acc, h => insertAll_asc xs _ (insertS_asc x acc h)

theorem collect_asc (z : Bool) : ∀ (fs : List (Feat × List Nat)) (acc : List Nat),
    Asc acc → Asc (collect z fs acc)
  | [], _, h => h
  | f :: fs, acc, h => by
      apply collect_asc z fs
      show Asc (cond (featureOn f.1 z) _ _)
      cases featureOn f.1 z with
      | true => exact insertAll_asc f.2 acc h
      | false => exact h

/-- Each lookup is applied once, in ascending LookupList order. -/
theorem lookupOrder_asc (z : Bool) (fs : List (Feat × List Nat)) : Asc (lookupOrder z fs) :=
  collect_asc z fs [] True.intro

theorem insertAll_mem : ∀ (xs acc : List Nat) (y : Nat),
    y ∈ insertAll xs acc → y ∈ xs ∨ y ∈ acc
  | [], _, _, h => Or.inr h
  | x :: xs, acc, y, h => by
      cases insertAll_mem xs (insertS x acc) y h with
      | inl hx => exact Or.inl (.tail x hx)
      | inr hi =>
          cases mem_insertS x acc y hi with
          | inl he => rw [he]; exact Or.inl (.head xs)
          | inr ha => exact Or.inr ha

theorem mem_insertAll : ∀ (xs acc : List Nat) (y : Nat),
    (y ∈ xs ∨ y ∈ acc) → y ∈ insertAll xs acc
  | [], _, _, h => by
      cases h with
      | inl hx => cases hx
      | inr ha => exact ha
  | x :: xs, acc, y, h => by
      apply mem_insertAll xs (insertS x acc) y
      cases h with
      | inl hx =>
          cases hx with
          | head => exact Or.inr (insertS_mem x acc x (Or.inl rfl))
          | tail _ hx => exact Or.inl hx
      | inr ha => exact Or.inr (insertS_mem x acc y (Or.inr ha))

/-- Every lookup applied belongs to an enabled feature. -/
theorem collect_sound (z : Bool) : ∀ (fs : List (Feat × List Nat)) (acc : List Nat) (y : Nat),
    y ∈ collect z fs acc → y ∈ acc ∨ ∃ f, f ∈ fs ∧ featureOn f.1 z = true ∧ y ∈ f.2
  | [], _, _, h => Or.inl h
  | f :: fs, acc, y, h => by
      cases collect_sound z fs _ y h with
      | inr he =>
          obtain ⟨f', hf, hon, hy⟩ := he
          exact Or.inr ⟨f', .tail f hf, hon, hy⟩
      | inl hacc =>
          revert hacc
          cases hon : featureOn f.1 z with
          | false => exact Or.inl
          | true =>
              intro hacc
              cases insertAll_mem f.2 acc y hacc with
              | inl hx => exact Or.inr ⟨f, .head fs, hon, hx⟩
              | inr ha => exact Or.inl ha

/-- Every lookup of an enabled feature is applied. -/
theorem collect_complete (z : Bool) : ∀ (fs : List (Feat × List Nat)) (acc : List Nat) (y : Nat),
    (y ∈ acc ∨ ∃ f, f ∈ fs ∧ featureOn f.1 z = true ∧ y ∈ f.2) → y ∈ collect z fs acc
  | [], _, _, h => by
      cases h with
      | inl ha => exact ha
      | inr he =>
          obtain ⟨_, hf, _, _⟩ := he
          cases hf
  | f :: fs, acc, y, h => by
      apply collect_complete z fs
      have keep : y ∈ acc → y ∈ cond (featureOn f.1 z) (insertAll f.2 acc) acc := by
        intro ha
        cases featureOn f.1 z with
        | true => exact mem_insertAll f.2 acc y (Or.inr ha)
        | false => exact ha
      cases h with
      | inl ha => exact Or.inl (keep ha)
      | inr he =>
          obtain ⟨f', hf, hon, hy⟩ := he
          cases hf with
          | head =>
              refine Or.inl ?_
              rw [hon]
              exact mem_insertAll f.2 acc y (Or.inl hy)
          | tail _ hf => exact Or.inr ⟨f', hf, hon, hy⟩

/-- The lookups applied are exactly those of the enabled features. -/
theorem lookupOrder_mem (z : Bool) (fs : List (Feat × List Nat)) (y : Nat) :
    (y ∈ lookupOrder z fs → ∃ f, f ∈ fs ∧ featureOn f.1 z = true ∧ y ∈ f.2) ∧
    ((∃ f, f ∈ fs ∧ featureOn f.1 z = true ∧ y ∈ f.2) → y ∈ lookupOrder z fs) := by
  refine ⟨fun h => ?_, fun h => collect_complete z fs [] y (Or.inr h)⟩
  cases collect_sound z fs [] y h with
  | inl hn => cases hn
  | inr he => exact he

/-- The lookups a run applies when its language system names a required feature whose lookups
    are `req`: those are applied whatever the feature's tag, and the optional features follow
    `featureOn` (OpenType 1.9.1, LangSys `requiredFeatureIndex`). -/
def planOrder (z : Bool) (req : List Nat) (fs : List (Feat × List Nat)) : List Nat :=
  collect z fs (insertAll req [])

/-- Each lookup of the plan is applied once, in ascending LookupList order. -/
theorem planOrder_asc (z : Bool) (req : List Nat) (fs : List (Feat × List Nat)) :
    Asc (planOrder z req fs) :=
  collect_asc z fs _ (insertAll_asc req [] True.intro)

/-- The lookups applied are exactly the required feature's and those of the enabled optional
    features: a required feature is applied even when its tag is one `featureOn` turns off. -/
theorem planOrder_mem (z : Bool) (req : List Nat) (fs : List (Feat × List Nat)) (y : Nat) :
    y ∈ planOrder z req fs ↔ y ∈ req ∨ ∃ f, f ∈ fs ∧ featureOn f.1 z = true ∧ y ∈ f.2 := by
  constructor
  · intro h
    cases collect_sound z fs _ y h with
    | inl ha =>
        cases insertAll_mem req [] y ha with
        | inl hr => exact Or.inl hr
        | inr hn => cases hn
    | inr he => exact Or.inr he
  · intro h
    apply collect_complete z fs _ y
    cases h with
    | inl hr => exact Or.inl (mem_insertAll req [] y (Or.inl hr))
    | inr he => exact Or.inr he

/-- With no required feature the plan is `lookupOrder`. -/
theorem planOrder_no_required (z : Bool) (fs : List (Feat × List Nat)) :
    planOrder z [] fs = lookupOrder z fs := rfl

/-! ### Units: font units to 1/64 px -/

/-- A magnitude `mag` in font units at `s` 1/64 px per em with `upem` units per em, rounded
    to nearest, ties up (away from zero once the sign is restored). -/
def scaleN (mag s upem : Nat) : Nat :=
  cond (Nat.beq upem 0) 0 ((2 * mag * s + upem) / (2 * upem))

theorem beq_pos {u : Nat} (h : 0 < u) : Nat.beq u 0 = false := by
  cases u with
  | zero => exact absurd h (Nat.lt_irrefl 0)
  | succ _ => rfl

theorem lt_two_mul {u : Nat} (h : 0 < u) : u < 2 * u := by
  rw [Nat.two_mul]
  exact Nat.lt_add_of_pos_right h

theorem two_pos {u : Nat} (h : 0 < u) : 0 < 2 * u :=
  Nat.lt_trans h (lt_two_mul h)

/-- The scaled value is within half a 1/64 px of the exact one:
    `scaleN * upem - 1/2 upem ≤ mag * s < scaleN * upem + 1/2 upem`, doubled. -/
theorem scale_near (mag s upem : Nat) (h : 0 < upem) :
    scaleN mag s upem * (2 * upem) ≤ 2 * mag * s + upem ∧
    2 * mag * s + upem < (scaleN mag s upem + 1) * (2 * upem) := by
  unfold scaleN
  rw [beq_pos h]
  exact ⟨Flex.div_mul_le' _ _ (two_pos h), Flex.lt_div_succ_mul _ _ (two_pos h)⟩

theorem scale_mono (s upem : Nat) {a b : Nat} (hab : a ≤ b) : scaleN a s upem ≤ scaleN b s upem := by
  unfold scaleN
  cases hu : Nat.beq upem 0 with
  | true => exact Nat.le_refl 0
  | false =>
      have hpos : 0 < upem := by
        cases upem with
        | zero => cases hu
        | succ _ => exact Nat.succ_pos _
      apply Flex.div_mono _ (two_pos hpos)
      apply Nat.add_le_add_right
      exact Nat.mul_le_mul_right s (Nat.mul_le_mul_left 2 hab)

/-- A length that is a whole number of 1/64 px is kept exactly. -/
theorem scale_exact (s upem k mag : Nat) (h : 0 < upem) (hk : mag * s = k * upem) :
    scaleN mag s upem = k := by
  unfold scaleN
  rw [beq_pos h]
  have e : 2 * mag * s = k * (2 * upem) := by
    rw [Grid.mul_assoc', hk, ← Grid.mul_assoc', Nat.mul_comm 2 k, Grid.mul_assoc']
  rw [e]
  apply Flex.div_unique (two_pos h) (Nat.le_add_right _ _)
  rw [Flex.add_mul', Nat.one_mul]
  exact Nat.add_lt_add_left (lt_two_mul h) _

theorem scale_zero (s upem : Nat) : scaleN 0 s upem = 0 := by
  cases hu : upem with
  | zero => rfl
  | succ u => exact scale_exact s (u + 1) 0 0 (Nat.succ_pos u) (by rw [Nat.zero_mul, Nat.zero_mul])

/-- No overflow in `u64`: magnitudes below 2^20 font units, sizes below 2^32 / 64 px, and
    `upem` below 2^16. -/
theorem scale_fits_u64 {mag s upem : Nat} (hm : mag < 1048576) (hs : s < 4294967296)
    (hu : upem < 65536) : 2 * mag * s + upem < 18446744073709551616 := by
  have h1 : 2 * mag * s ≤ 2 * 1048576 * 4294967296 :=
    Nat.mul_le_mul (Nat.mul_le_mul_left 2 (Nat.le_of_lt hm)) (Nat.le_of_lt hs)
  have h2 : 2 * mag * s + upem ≤ 2 * 1048576 * 4294967296 + 65536 :=
    Nat.add_le_add h1 (Nat.le_of_lt hu)
  exact Nat.lt_of_le_of_lt h2 (by decide)

/-! ### Signed lengths -/

/-- A signed length, `p - n`. -/
structure Z where
  p : Nat
  n : Nat

def Z.zero : Z := ⟨0, 0⟩
def Z.add (a b : Z) : Z := ⟨a.p + b.p, a.n + b.n⟩
def Z.sub (a b : Z) : Z := ⟨a.p + b.n, a.n + b.p⟩
def Z.ofNat (k : Nat) : Z := ⟨k, 0⟩
/-- Same value. -/
def Z.Eqv (a b : Z) : Prop := a.p + b.n = b.p + a.n
/-- The value as (positive part, negative part), normalized. -/
def Z.norm (a : Z) : Nat × Nat := (a.p - a.n, a.n - a.p)

/-- A signed font-unit value (`neg`, `mag`) scaled to 1/64 px. -/
def scaleS (neg : Bool) (mag s upem : Nat) : Z :=
  cond neg ⟨0, scaleN mag s upem⟩ ⟨scaleN mag s upem, 0⟩

/-- Rounding is symmetric: a value and its negation scale to opposite lengths. -/
theorem scale_symmetric (mag s upem : Nat) :
    Z.Eqv ((scaleS true mag s upem).add (scaleS false mag s upem)) Z.zero := by
  show 0 + scaleN mag s upem + 0 = 0 + (scaleN mag s upem + 0)
  rw [Nat.zero_add, Nat.zero_add]

theorem Z.add_assoc (a b c : Z) : (a.add b).add c = a.add (b.add c) := by
  show (⟨a.p + b.p + c.p, a.n + b.n + c.n⟩ : Z) = ⟨a.p + (b.p + c.p), a.n + (b.n + c.n)⟩
  rw [Nat.add_assoc, Nat.add_assoc]

theorem Z.add_zero (a : Z) : a.add Z.zero = a := rfl

theorem Z.add_right_comm (a b c : Z) : (a.add b).add c = (a.add c).add b := by
  show (⟨a.p + b.p + c.p, a.n + b.n + c.n⟩ : Z) = ⟨a.p + c.p + b.p, a.n + c.n + b.n⟩
  rw [Nat.add_right_comm a.p b.p c.p, Nat.add_right_comm a.n b.n c.n]

theorem Z.zero_add (a : Z) : Z.zero.add a = a := by
  show (⟨0 + a.p, 0 + a.n⟩ : Z) = a
  rw [Nat.zero_add, Nat.zero_add]

theorem Z.eqv_refl (a : Z) : Z.Eqv a a := rfl

theorem Z.eqv_symm {a b : Z} (h : Z.Eqv a b) : Z.Eqv b a := h.symm

theorem Z.eqv_trans {a b c : Z} (h1 : Z.Eqv a b) (h2 : Z.Eqv b c) : Z.Eqv a c := by
  unfold Z.Eqv at *
  apply CookieImport.add_right_cancel b.n
  rw [Nat.add_right_comm, h1, Nat.add_right_comm, h2, Nat.add_right_comm]

theorem Z.eqv_add {a a' : Z} (c : Z) (h : Z.Eqv a a') : Z.Eqv (a.add c) (a'.add c) := by
  show a.p + c.p + (a'.n + c.n) = a'.p + c.p + (a.n + c.n)
  rw [Nat.add_add_add_comm, h, Nat.add_add_add_comm]

theorem Z.sub_add_eqv (a b : Z) : Z.Eqv ((a.sub b).add b) a := by
  show a.p + b.n + b.p + a.n = a.p + (a.n + b.p + b.n)
  rw [Nat.add_assoc, Nat.add_assoc, Nat.add_assoc]
  exact congrArg (a.p + ·) (by rw [Nat.add_comm b.n, Nat.add_comm b.p a.n, Nat.add_assoc])

theorem Z.add_sub_eqv (a b : Z) : Z.Eqv (a.add (b.sub a)) b := by
  show a.p + (b.p + a.n) + b.n = b.p + (a.n + (b.n + a.p))
  rw [Nat.add_left_comm, Nat.add_assoc, Nat.add_assoc, Nat.add_comm b.n a.p,
    Nat.add_left_comm a.n a.p, Nat.add_comm a.n]

/-! ### Runs: one advance for measuring and painting -/

/-- A shaped glyph, in 1/64 px: kerning before it, its advance, the spacing after it, and its
    drawing offsets from the pen (mark attachment). -/
structure SG where
  gid : Nat
  kern : Z
  adv : Nat
  sp : Z
  dx : Z
  dy : Z

/-- How far a glyph moves the pen. -/
def SG.step (g : SG) : Z := (g.kern.add (Z.ofNat g.adv)).add g.sp

/-- The measured width of a run: the sum of its steps. -/
def width : List SG → Z
  | [] => Z.zero
  | g :: gs => g.step.add (width gs)

/-- Painting a run from `pen`: where each glyph is drawn (`x`, `y` offset), and the pen after
    the last glyph. -/
def paint (pen : Z) : List SG → List (Z × Z) × Z
  | [] => ([], pen)
  | g :: gs =>
      (((pen.add g.kern).add g.dx, g.dy) :: (paint (pen.add g.step) gs).1,
        (paint (pen.add g.step) gs).2)

/-- Measurement and paint agree: the pen after painting a run has moved by exactly its
    measured width. -/
theorem paint_end (pen : Z) : ∀ (rs : List SG), (paint pen rs).2 = pen.add (width rs)
  | [] => rfl
  | g :: gs => by
      show (paint (pen.add g.step) gs).2 = pen.add (g.step.add (width gs))
      rw [paint_end (pen.add g.step) gs, Z.add_assoc]

theorem width_app : ∀ (a b : List SG), width (a ++ b) = (width a).add (width b)
  | [], b => (Z.zero_add (width b)).symm
  | g :: a, b => by
      show g.step.add (width (a ++ b)) = (g.step.add (width a)).add (width b)
      rw [width_app a b, Z.add_assoc]

/-- Painting a concatenation: the second part starts where the first part's width ends. -/
theorem paint_app (pen : Z) : ∀ (a b : List SG),
    (paint pen (a ++ b)).1 = (paint pen a).1 ++ (paint (pen.add (width a)) b).1
  | [], b => rfl
  | g :: a, b => by
      show _ :: (paint (pen.add g.step) (a ++ b)).1 = _ :: ((paint (pen.add g.step) a).1 ++ _)
      rw [paint_app (pen.add g.step) a b, Z.add_assoc pen g.step (width a)]
      rfl

/-- Where a glyph is drawn: the pen, the width of everything before it, its kerning and its
    offset. -/
theorem paint_at (pen : Z) (a : List SG) (g : SG) (b : List SG) :
    (paint pen (a ++ g :: b)).1 = (paint pen a).1 ++
      ((((pen.add (width a)).add g.kern).add g.dx, g.dy) ::
        (paint ((pen.add (width a)).add g.step) b).1) :=
  paint_app pen a (g :: b)

/-- Offsets move a glyph, never the pen: the width ignores them. -/
theorem step_offsets (g : SG) (dx dy : Z) : ({ g with dx := dx, dy := dy } : SG).step = g.step :=
  rfl

/-! ### Mark-to-base attachment -/

/-- A glyph the backward base search stops at: not GDEF class 3. -/
def baseCand (cls : Nat) : Bool := !Nat.beq cls 3

/-- The base of a mark: `before` is the glyphs before the mark, nearest first; `some k` is the
    `k`-th nearest (counting from 0), the first that is not a mark. Production computes it for
    every glyph in one forward pass that keeps the last candidate seen: by the two cases below,
    the base of a glyph is the glyph just before it when that is a candidate, and otherwise the
    base of that glyph. -/
def baseOf (cls : Nat → Nat) : List SG → Option Nat
  | [] => none
  | g :: gs => cond (baseCand (cls g.gid)) (some 0) ((baseOf cls gs).map Nat.succ)

/-- The base found is not a mark and every glyph between it and the mark is one. -/
theorem baseOf_spec (cls : Nat → Nat) : ∀ (before : List SG) (k : Nat),
    baseOf cls before = some k →
    ∃ mid b rest, before = mid ++ b :: rest ∧ mid.length = k ∧ baseCand (cls b.gid) = true ∧
      All (fun g => baseCand (cls g.gid) = false) mid
  | [], _, h => by cases h
  | g :: gs, k, h => by
      revert h
      show cond (baseCand (cls g.gid)) _ _ = _ → _
      cases hc : baseCand (cls g.gid) with
      | true =>
          intro h
          cases h
          exact ⟨[], g, gs, rfl, rfl, hc, True.intro⟩
      | false =>
          cases hb : baseOf cls gs with
          | none => intro h; cases h
          | some j =>
              intro h
              cases h
              obtain ⟨mid, b, rest, hs, hl, hbc, hm⟩ := baseOf_spec cls gs j hb
              exact ⟨g :: mid, b, rest, by rw [hs]; rfl, by rw [← hl]; rfl, hbc, ⟨hc, hm⟩⟩

/-- No base: every glyph before the mark is a mark. -/
theorem baseOf_none (cls : Nat → Nat) : ∀ (before : List SG), baseOf cls before = none →
    All (fun g => baseCand (cls g.gid) = false) before
  | [], _ => True.intro
  | g :: gs, h => by
      revert h
      show cond (baseCand (cls g.gid)) _ _ = _ → _
      cases hc : baseCand (cls g.gid) with
      | true => intro h; cases h
      | false =>
          cases hb : baseOf cls gs with
          | none => intro _; exact ⟨hc, baseOf_none cls gs hb⟩
          | some _ => intro h; cases h

/-- A mark is attached when it is covered, has a base, the base is covered, and the base has an
    anchor for the mark's class. -/
def attaches (markCov hasBase baseCov anchor : Bool) : Bool :=
  markCov && hasBase && baseCov && anchor

theorem attaches_iff (a b c d : Bool) (h : attaches a b c d = true) :
    a = true ∧ b = true ∧ c = true ∧ d = true := by
  cases a <;> cases b <;> cases c <;> cases d <;> first | exact ⟨rfl, rfl, rfl, rfl⟩ | cases h

/-- The mark `m`'s horizontal offset so that its anchor `max` meets the anchor `bax` of the
    base `b`, with the marks `mid` between them. -/
def attachDx (b : SG) (mid : List SG) (m : SG) (bax max : Z) : Z :=
  ((b.kern.add b.dx).add bax).sub ((b.step.add (width mid)).add (m.kern.add max))

/-- The mark's vertical offset. -/
def attachDy (b : SG) (bay may : Z) : Z := (b.dy.add bay).sub may

/-- The mark, attached. -/
def attach (b : SG) (mid : List SG) (m : SG) (bax bay max may : Z) : SG :=
  { m with dx := attachDx b mid m bax max, dy := attachDy b bay may }

theorem Z.eqv_add_left (P : Z) {a b : Z} (h : Z.Eqv a b) : Z.Eqv (P.add a) (P.add b) := by
  show P.p + a.p + (P.n + b.n) = P.p + b.p + (P.n + a.n)
  rw [Nat.add_add_add_comm, h, Nat.add_add_add_comm]

theorem eqv_shift (P a b : Z) : Z.Eqv ((P.add a).add (b.sub a)) (P.add b) := by
  rw [Z.add_assoc]
  exact Z.eqv_add_left P (Z.add_sub_eqv a b)

/-- Mark-to-base attachment: painted from any pen, the attached mark's anchor meets its base's
    anchor, horizontally and vertically, whatever comes before the base or after the mark. -/
theorem mark_anchor_meets (pen : Z) (pre mid post : List SG) (b m : SG) (bax bay max may : Z) :
    ∃ p₁ p₂ xb xm,
      (paint pen (pre ++ b :: (mid ++ attach b mid m bax bay max may :: post))).1 =
        (paint pen pre).1 ++ (xb, b.dy) :: ((paint p₁ mid).1 ++
          (xm, attachDy b bay may) :: (paint p₂ post).1) ∧
      Z.Eqv (xm.add max) (xb.add bax) ∧ Z.Eqv ((attachDy b bay may).add may) (b.dy.add bay) := by
  refine ⟨(pen.add (width pre)).add b.step,
    (((pen.add (width pre)).add b.step).add (width mid)).add
      (attach b mid m bax bay max may).step,
    ((pen.add (width pre)).add b.kern).add b.dx,
    ((((pen.add (width pre)).add b.step).add (width mid)).add m.kern).add
      (attachDx b mid m bax max), ?_, ?_, Z.sub_add_eqv _ _⟩
  · rw [paint_at pen pre b, paint_at ((pen.add (width pre)).add b.step) mid]
    rfl
  · have e1 : (((((pen.add (width pre)).add b.step).add (width mid)).add m.kern).add
          (attachDx b mid m bax max)).add max =
        ((pen.add (width pre)).add ((b.step.add (width mid)).add (m.kern.add max))).add
          (attachDx b mid m bax max) := by
      rw [Z.add_right_comm _ (attachDx b mid m bax max) max,
        Z.add_assoc (pen.add (width pre)) b.step (width mid),
        Z.add_assoc ((pen.add (width pre)).add (b.step.add (width mid))) m.kern max,
        Z.add_assoc (pen.add (width pre)) (b.step.add (width mid)) (m.kern.add max)]
    have e2 : (((pen.add (width pre)).add b.kern).add b.dx).add bax =
        (pen.add (width pre)).add ((b.kern.add b.dx).add bax) := by
      rw [Z.add_assoc (pen.add (width pre)) b.kern b.dx,
        Z.add_assoc (pen.add (width pre)) (b.kern.add b.dx) bax]
    rw [e1, e2]
    exact eqv_shift _ _ _

/-- Attaching a mark never changes the measured width. -/
theorem attach_keeps_width (pre post mid : List SG) (b m : SG) (bax bay max may : Z) :
    width (pre ++ attach b mid m bax bay max may :: post) = width (pre ++ m :: post) := by
  rw [width_app, width_app]
  rfl

/-! ### Letter spacing per cluster -/

/-- Whether the spacing goes after a glyph: it is the last, or the next glyph starts a new
    cluster. -/
def spAfter (last nextCont : Bool) : Bool := last || !nextCont

/-- The spacing after each glyph of a run, from the glyphs' continuation flags. -/
def spacing (ls : Z) : List Bool → List Z
  | [] => []
  | [_] => [ls]
  | _ :: c :: cs => cond (spAfter false c) ls Z.zero :: spacing ls (c :: cs)

/-- The clusters of a run: its first glyph and every glyph that does not continue a cluster. -/
def starts : List Bool → Nat
  | [] => 0
  | [_] => 1
  | _ :: c :: cs => cond c 0 1 + starts (c :: cs)

def sumZ : List Z → Z
  | [] => Z.zero
  | z :: zs => z.add (sumZ zs)

/-- `k` times `ls`. -/
def rep (ls : Z) : Nat → Z
  | 0 => Z.zero
  | k + 1 => ls.add (rep ls k)

/-- The spacing of a run is once per cluster (not once per character, nor per glyph). -/
theorem spacing_total (ls : Z) : ∀ (cs : List Bool), sumZ (spacing ls cs) = rep ls (starts cs)
  | [] => rfl
  | [_] => rfl
  | _ :: c :: cs => by
      show (cond (spAfter false c) ls Z.zero).add (sumZ (spacing ls (c :: cs))) =
        rep ls (cond c 0 1 + starts (c :: cs))
      rw [spacing_total ls (c :: cs)]
      cases c with
      | true =>
          show Z.zero.add _ = rep ls (0 + _)
          rw [Nat.zero_add, Z.zero_add]
      | false =>
          show ls.add _ = rep ls (1 + _)
          rw [Nat.add_comm]
          rfl

/-- No spacing inside a cluster: a mark stays against its base. -/
theorem spacing_in_cluster (ls : Z) (a : Bool) (cs : List Bool) :
    spacing ls (a :: true :: cs) = Z.zero :: spacing ls (true :: cs) := rfl

/-- One spacing per glyph slot. -/
theorem spacing_length (ls : Z) : ∀ (cs : List Bool), (spacing ls cs).length = cs.length
  | [] => rfl
  | [_] => rfl
  | _ :: c :: cs => congrArg (· + 1) (spacing_length ls (c :: cs))

/-! ### Examples (1/64 px; Liberation Sans 2.1.5 values, `upem` 2048, 16 px so `s` = 1024) -/

/-- Model glyph ids: the tone letters U+02E5 to U+02E9 are 1 to 5; 159, 158, 109, 954 and 92
    stand for the contour glyphs `uni02E502E902E9`, `uni02E502E902E8`, `uni02E502E9`,
    `uni02E902E902E8` and `uni02E902E6`. The sets keep the font's preference order. -/
def toneSet (g : Nat) : List (Nat × List Nat) :=
  cond (Nat.beq g 1) [(159, [5, 5]), (158, [5, 4]), (109, [5])]
    (cond (Nat.beq g 5) [(954, [5, 4]), (92, [2])] [])

/-- The `ccmp` tone-letter lookup of Liberation Sans and Serif (lookup 3, flag 0). -/
def toneLookup : LigLookup := ⟨fun _ => false, toneSet⟩

/-- A ligature lookup with `IGNORE_MARKS` over a model `f`+`i` ligature (70, 73 to 64257),
    with 300 a GDEF class 3 mark. -/
def fiLookup : LigLookup :=
  ⟨fun g => skipped 8 (cond (Nat.beq g 300) 3 1) 0 false,
    fun g => cond (Nat.beq g 70) [(64257, [73])] []⟩

def sg (gid adv : Nat) : SG := ⟨gid, Z.zero, adv, Z.zero, Z.zero, Z.zero⟩

theorem shaping_examples :
    -- ˥˩˩ is one contour glyph with all three characters; ˥˩ is another.
    (shapeLigs [toneLookup] (seed id 0 [1, 5, 5])).map Gl.gid = [159] ∧
    srcOf (shapeLigs [toneLookup] (seed id 0 [1, 5, 5])) = [0, 1, 2] ∧
    (shapeLigs [toneLookup] (seed id 0 [1, 5])).map Gl.gid = [109] ∧
    -- The longest is preferred because the font lists it first; the walk resumes after it.
    (shapeLigs [toneLookup] (seed id 0 [1, 5, 5, 5])).map Gl.gid = [159, 5] ∧
    (shapeLigs [toneLookup] (seed id 0 [5, 1, 5, 5])).map Gl.gid = [5, 159] ∧
    -- A set member needing more glyphs than are left is not matched (˩ at the end).
    (shapeLigs [toneLookup] (seed id 0 [5])).map Gl.gid = [5] ∧
    -- Latin text is untouched: Liberation has no `f`+`i` ligature.
    (shapeLigs [toneLookup] (seed id 0 [70, 73])).map Gl.gid = [70, 73] ∧
    -- A skipped mark between components follows the ligature and keeps its character.
    (shapeLigs [fiLookup] (seed id 0 [70, 300, 73])).map Gl.gid = [64257, 300] ∧
    srcOf (shapeLigs [fiLookup] (seed id 0 [70, 300, 73])) = [0, 2, 1] ∧
    -- Liberation Sans `latn` GSUB: `ccmp` (1, 2, 3) is applied, `dlig` (0), `subs` and `sups`
    -- (6, 5) are not, with or without letter-spacing.
    lookupOrder true [(.ccmp, [1, 2, 3]), (.dlig, [0]), (.other, [6]), (.other, [5])] =
      [1, 2, 3] ∧
    lookupOrder false [(.ccmp, [1, 2, 3]), (.dlig, [0]), (.other, [6]), (.other, [5])] =
      [1, 2, 3] ∧
    -- A face with `liga`: dropped under letter-spacing; lookups in index order, once each.
    lookupOrder true [(.liga, [4, 2]), (.ccmp, [2, 0])] = [0, 2, 4] ∧
    lookupOrder false [(.liga, [4, 2]), (.ccmp, [2, 0])] = [0, 2] ∧
    -- Scaling at 16 px: 784 units (a tone letter) is 392/64 px, 1111 (the contour glyph)
    -- 556, 1139 (`e`) 570, 275 and 580 (anchor x) 138 and 290.
    (scaleN 784 1024 2048, scaleN 1111 1024 2048, scaleN 1139 1024 2048,
      scaleN 275 1024 2048, scaleN 580 1024 2048) = (392, 556, 570, 138, 290) ∧
    -- The contour glyph measures 556, not three letters' 1176.
    (width [sg 159 556]).norm = (556, 0) ∧
    (width [sg 1 392, sg 5 392, sg 5 392]).norm = (1176, 0) ∧
    -- `e` + U+0301 in Liberation Sans: base anchor (580, 1540), mark anchor (-275, 1540): the
    -- acute is drawn at 428 = 570 - 142, its anchor at 428 - 138 = 290, the base's anchor.
    (attachDx (sg 101 570) [] (sg 769 0) ⟨290, 0⟩ ⟨0, 138⟩).norm = (0, 142) ∧
    ((paint Z.zero [sg 101 570, attach (sg 101 570) [] (sg 769 0) ⟨290, 0⟩ ⟨770, 0⟩ ⟨0, 138⟩
        ⟨770, 0⟩]).1.map (fun d => (d.1.norm, d.2.norm))) = [((0, 0), (0, 0)), ((428, 0), (0, 0))] ∧
    (paint Z.zero [sg 101 570, attach (sg 101 570) [] (sg 769 0) ⟨290, 0⟩ ⟨770, 0⟩ ⟨0, 138⟩
        ⟨770, 0⟩]).2.norm = (570, 0) ∧
    -- Spacing of 1 px (64) on `e` + U+0301 is added once, after the mark; on the ligature ˥˩˩
    -- once.
    (spacing ⟨64, 0⟩ [false, true]).map Z.norm = [(0, 0), (64, 0)] ∧
    (sumZ (spacing ⟨64, 0⟩ [false, true])).norm = (64, 0) ∧
    (sumZ (spacing ⟨64, 0⟩ [false])).norm = (64, 0) := by
  decide

end Shaping

end MoliSpec
