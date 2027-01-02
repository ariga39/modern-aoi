extends "res://tests/test_kaitou_floor_a.gd"

## Same arguments as Floor A. Run play_1x or play_2x with a fresh profile,
## then reload in another process with the play_2x profile and output directory.

var calendar_seen: bool = false

# Give the inherited geometry checks the current frame crop without changing the blueprint.
func _verify(parent: Control, specs: Array) -> String:
	var checked: Array = specs.duplicate()
	for i: int in specs.size():
		var spec: Dictionary = specs[i]
		if spec["kind"] != "TimelineTrack":
			continue
		var key: String = spec["track_key"]
		var grid: Array = _values().get("track_grid:" + key, [])
		if grid.is_empty():
			continue
		if grid.size() != 3:
			return key + " invalid track grid"
		var cols: int = BlueprintData.integer(grid[0])
		var rows: int = BlueprintData.integer(grid[1])
		var frame: int = BlueprintData.integer(grid[2])
		if cols <= 0 or rows <= 0 or frame < 0 or frame >= cols * rows:
			return key + " invalid frame index or dimensions"
		var data: Dictionary = loader.load_media(BlueprintData.dict(loader.view["tracks"][key]))
		var cell: Vector2 = Vector2(BlueprintData.number(data["cell_w"]), BlueprintData.number(data["cell_h"]))
		if cell * Vector2(cols, rows) != AoiSprite.logical(data):
			return key + " grid disagrees with AGF cell dimensions"
		if data.has("texture"):
			var sprite: AoiSprite = parent.get_node_or_null(NodePath(str(spec["id"]))) as AoiSprite
			var atlas: AtlasTexture = sprite.texture as AtlasTexture if sprite else null
			if not atlas or not atlas.atlas:
				return key + " missing frame texture"
			var logical: Vector2 = Vector2(BlueprintData.number(data["logical_w"]), BlueprintData.number(data["logical_h"]))
			var pixels: Vector2 = cell * (atlas.atlas.get_size() / logical)
			var origin: Vector2 = Vector2(frame % cols, floori(float(frame) / cols)) * pixels
			if atlas.region != Rect2(origin, pixels):
				return key + " incorrect frame crop"
		var sliced: Dictionary = spec.duplicate()
		sliced["crop"] = {"Grid": {"cols": cols, "rows": rows}}
		checked[i] = sliced
	return super._verify(parent, checked)

func _first(key: String) -> String:
	var rows: Array = _rows(key)
	if not _check(not rows.is_empty(), "No " + key):
		return ""
	return str(BlueprintData.dict(rows[0])["instance_id"])

func _advance(destination: String) -> void:
	var skip_lines: bool = pending_view.is_empty() and _screen() == "MessageWnd"
	if skip_lines:
		pending_view = loader.view
	for i: int in 600:
		if failed or _screen() == destination:
			break
		match _screen():
			"MessageWnd":
				if _rows("choices").is_empty():
					_send("advance")
				else:
					_send("choose", _first("choices"))
			"CalendarTransition":
				if not calendar_seen:
					if not pending_view.is_empty():
						loader.render(pending_view)
						pending_view = {}
					await _capture("calendar", "CalendarTransition")
					calendar_seen = true
				_send("calendar:confirm")
			"RankingWnd", "OfficeMapView":
				_send("back")
			_:
				_expect(false, "Unexpected " + _screen())
				return
	_expect(_screen() == destination, "Did not reach " + destination)
	if skip_lines and not failed and not pending_view.is_empty():
		loader.render(pending_view)
		pending_view = {}

func _exercise() -> void:
	if phase == "reload":
		_send("open:load")
		_send("slot:select:5")
		_expect("Office_PostRaid" in str(_values().get("selected_slot_info")), "Missing office note")
		_send("slot:commit")
		_expect(_screen() == "OfficeWnd" and not str(_values().get("season_summary", "")).is_empty(), "Office not restored")
		_send("office:gather")
		_expect(_screen() == "OfficeGatherMap", "Gather guidance replayed after reload")
		_send("back")
		_save(6)
		_expect(_campaign(5) == _campaign(6) and not _campaign(5).is_empty(), "Campaign changed on cold reload")
		await _extras()
		if not failed:
			print("FULL_GAME_RELOAD_PASS")
		return
	if not _check(phase in ["play_1x", "play_2x"], "Unknown phase"):
		return
	_send("route:new_game")
	await _capture("calendar", "CalendarTransition")
	calendar_seen = true
	_send("calendar:confirm")
	_expect(_screen() == "MessageWnd", "Missing opening")
	await _advance("OfficeWnd")
	await _capture("office", "OfficeWnd")
	_expect(_values()["rank_str"] == "--", "Unexpected initial rank")
	_send("office:ranking")
	_expect(_rows("ranking_rows").is_empty() and _values().has("unpublished"), "Missing publication notice")
	await _capture("rank_notice", "RankingWnd")
	_send("back")
	await _streamer("office")
	if failed:
		return
	_send("office:status")
	await _capture("statusgrowth", "StatusGrowth")
	_send("back")
	_send("office:cardctrl")
	await _capture("cardctrl", "CardCtrl")
	_expect(_rows("card_page").size() == 4, "Expected four distinct opening cards")
	_expect(_rows("deck_cards").size() >= 6, "Small deck")
	var count: int = str(_values().get("deck_all_on")).to_int()
	_send("deck:toggle", _first("card_page"))
	_expect(str(_values().get("deck_all_on")).to_int() == count - 1, "Toggle failed")
	_send("cards:apply")
	_expect(_screen() == "OfficeWnd", "Apply failed")
	# Verify persistence, then take the full deck so the raid can outlast three rooms.
	_send("office:cardctrl")
	_expect(str(_values().get("deck_all_on")).to_int() == count - 1, "Deck change was lost")
	_send("deck:select_all")
	_expect(_values()["deck_all_on"] == _values()["deck_all_tot"], "Incomplete raid deck")
	_send("cards:apply")
	_expect(_screen() == "OfficeWnd", "Full deck apply failed")
	var date: String = str(_values().get("calendar_date"))
	var stock: Variant = _values().get("stock")
	_send("office:prepara")
	_expect(_screen() == "MessageWnd", "Missing preparation guidance")
	await _advance("PreparaWnd")
	await _capture("prepara", "PreparaWnd")
	_send("prepara:pick:1")
	_expect(loader.view["modal"] == "confirm", "Missing preparation confirmation")
	_send("modal:confirm")
	await _advance("OfficeWnd")
	_expect(_values().get("calendar_date") != date and _values().get("stock") != stock, "Week or stock unchanged")
	_send("office:prepara")
	_expect(_screen() == "PreparaWnd", "Preparation guidance replayed")
	# A fresh deck has no unlocked skill for preparation 0.
	_send("prepara:pick:1")
	_send("modal:confirm")
	await _advance("OfficeWnd")
	_send("office:gather")
	_expect(_screen() == "MessageWnd", "Missing gather guidance")
	await _advance("OfficeGatherMap")
	await _capture("office_gather", "OfficeGatherMap")
	var building: String = _first("gather_targets")
	_send("gather:pick", building)
	await _advance("OfficeWnd")
	_expect(calendar_seen, "Missing calendar")
	# Gather through the calendar until a building with treasure is open.
	pending_view = loader.view
	for week: int in 120:
		_send("office:raid")
		if failed:
			return
		building = ""
		for target: Dictionary in _rows("raid_targets"):
			if target["instance_id"] == "bld_1":
				building = str(target["instance_id"])
				break
		if not building.is_empty():
			break
		_send("back")
		_send("office:gather")
		_expect(_screen() == "OfficeGatherMap", "Gather guidance replayed")
		_send("gather:pick", _first("gather_targets"))
		await _advance("OfficeWnd")
		if week % 10 == 0:
			print("GATHER ", week)
	loader.render(pending_view)
	pending_view = {}
	_expect(not building.is_empty(), "No treasure building")
	await _capture("office_mapview", "OfficeMapView")
	_send("raid:launch", building)
	await _raid()
	if failed:
		return
	_send("raid:finish")
	await _advance("OfficeWnd")
	# Fresh campaigns start with no spendable points.
	_send("office:status")
	var points: int = BlueprintData.integer(_values().get("remaining", 0))
	for action: String in _actions():
		if action.begins_with("growth:up:"):
			_send(action)
			if BlueprintData.integer(_values()["remaining"]) < points:
				break
	_expect(BlueprintData.integer(_values().get("remaining", 0)) < points, "No growth purchase with %d points" % points)
	_send("back")
	await _records()
	_save(5)
	await _extras()
	if not failed:
		print("FULL_GAME_1X_PASS" if scale_factor == 1 else "FULL_GAME_2X_PASS")

func _advance_raid_dialogue() -> bool:
	for line: int in 600:
		if failed or _screen() != "MessageWnd":
			return not failed
		if not _check(_rows("choices").is_empty(), "Unexpected raid choice"):
			return false
		_send("advance")
	return _check(_screen() != "MessageWnd", "Raid dialogue exceeded 600 lines")

func _raid() -> void:
	if not _advance_raid_dialogue() or not _check(_screen() == "InfiltrationWnd", "Raid launch reached " + _screen()):
		return
	_expect(BlueprintData.dict(loader.view["variants"])["raid_view"] == "map", "Missing route map")
	_expect(_gate().is_empty(), "Route map geometry")
	await _capture("raid_map", "InfiltrationWnd")
	_send("raid:toggle_map")
	_expect(BlueprintData.dict(loader.view["variants"])["raid_view"] == "room", "Missing room view")
	_expect(BlueprintData.dict(loader.view["tracks"]).has("interior"), "Missing room interior")
	await _capture("raid_room", "InfiltrationWnd")
	_send("raid:toggle_map")
	_expect(BlueprintData.dict(loader.view["variants"])["raid_view"] == "map", "Route map not restored")
	for charge: int in 2:
		if not _check(_actions().has("raid:prep:1"), "Missing preparation charge %d" % (charge + 1)):
			return
		_send("raid:prep:1")
	var route: Array[String] = ["move_103", "move_108"]
	var moved: bool = false
	var combo: bool = false
	for turn: int in 30:
		if not _advance_raid_dialogue() or _screen() != "InfiltrationWnd":
			break
		print("TURN ", turn, " room ", _values()["room"], " moves ", _actions().has("raid:move"), " hand ", _rows("raid_hand").size(), " loot ", _values()["treasures"])
		if moved and combo and BlueprintData.integer(_values()["treasures"]) > 0:
			_send("raid:retreat")
			break
		if _actions().has("raid:move"):
			_expect(BlueprintData.dict(loader.view["variants"])["raid_view"] == "map", "Missing move map")
			var room: Variant = _values()["room"]
			# Take the short route to the storage room, independent of dictionary order.
			if not _check(not route.is_empty(), "No treasure on the raid route"):
				return
			_send("raid:move", _first(str(route.pop_front())))
			moved = true
			if not _advance_raid_dialogue():
				return
			_expect(_values()["room"] != room, "No adjacent room movement")
			continue
		var hand: Array = _rows("raid_hand")
		_expect(turn != 0 or hand.size() >= 3, "Small opening hand")
		# Use the freshly drawn power cards first after the opening combo.
		if combo:
			hand = hand.duplicate()
			hand.reverse()
		for card: Dictionary in hand:
			var slot: String = "slot_" + str(card["instance_id"])
			for _page: int in ceili(hand.size() / 7.0):
				var visible_slot: bool = false
				for i: int in 7:
					var rows: Array = _rows("hand_%d" % i)
					if not rows.is_empty() and BlueprintData.dict(rows[0])["instance_id"] == slot:
						visible_slot = true
						break
				if visible_slot:
					break
				_send("raid:hand_page")
			_send("raid:select_card", slot)
			var tracks: Dictionary = loader.view["tracks"]
			if not combo and tracks.has("combo_0") and tracks.has("cutin"):
				combo = true
				await _capture("infiltration", "InfiltrationWnd")
				await _streamer("infiltration")
				# The opening cut-in spans 80 animation frames at two frames per default tick.
				_send("tick", "", 1)
				_expect(BlueprintData.dict(loader.view["tracks"]).has("cutin"), "Combo cut-in vanished after one tick")
				var overlay: AoiSprite = loader.find_child("cutin", true, false) as AoiSprite
				_expect(overlay != null and overlay.visible and overlay.modulate.a > 0 and overlay.modulate.a < 1, "Missing combo fade-in")
				_send("tick", "", 38)
				_expect(BlueprintData.dict(loader.view["tracks"]).has("cutin"), "Combo cut-in expired before its final tick")
				_send("tick", "", 1)
				_expect(not BlueprintData.dict(loader.view["tracks"]).has("cutin"), "Combo cut-in did not expire")
			# Allow one extra point for a guard while saving cards for the storage room.
			if combo and BlueprintData.number(_values()["power"]) > BlueprintData.number(_values()["difficulty"]):
				break
		_send("raid:execute")
	if not _advance_raid_dialogue():
		return
	_expect(moved and combo, "Missing raid move or combo cut-in: %s %s" % [moved, combo])
	await _capture("buildresult", "BuildResult")
	if not failed:
		_expect(not BlueprintData.dict(loader.view["tracks"]).has("cutin"), "Result cut-in leaked")
		_expect(not _values().has("raid_result_summary"), "Debug summary leaked")
		var score: int = 0
		var bonus: int = 0
		for i: int in 3:
			if not _check(_values().has("result_score_%d" % i) and _values().has("result_combo_%d" % i), "Missing turn result"):
				return
			score += str(_values()["result_score_%d" % i]).to_int()
			bonus += str(_values()["result_combo_%d" % i]).to_int()
		_expect(score == BlueprintData.integer(_values()["points_0"]), "Turn scores disagree with subtotal")
		_expect(bonus == BlueprintData.integer(_values()["points_1"]), "Turn bonuses disagree with subtotal")
		var subtotal: int = 0
		for i: int in 6:
			if not _check(_values().has("points_%d" % i), "Missing result points"):
				return
			if i < 5:
				subtotal += BlueprintData.integer(_values()["points_%d" % i])
		_expect(subtotal == BlueprintData.integer(_values()["points_5"]), "Inconsistent result total")

func _records() -> void:
	_send("office:ranking")
	_expect(_rows("ranking_rows").size() >= 40, "Ranking incomplete")
	await _capture("ranking", "RankingWnd")
	_send("back")
	_send("office:treasures")
	_expect(_rows("treasure_rows").size() == 150, "Treasure list incomplete")
	await _capture("treasures", "TreasureList")
	_send("treasures:tab:1")
	_send("treasures:inspect", _first("treasure_page"))
	_expect(_values().has("treasure_text"), "Missing treasure detail")
	await _capture("treasure_detail", "TreasureList")
	_send("detail:close")
	_send("back")
	_send("office:combos")
	var inspected: bool = false
	for tab: String in ["card", "res", "trea"]:
		var target: String = "combo:tab:" + tab
		_send(target)
		_expect(_values().get(target, false), "Wrong combo tab")
		await _capture("combos" if tab == "card" else "combos_" + tab, "ComboList")
		for action: String in _actions():
			if not inspected and action.begins_with("combo:inspect:"):
				_send(action)
				_expect(_values().has("combo_text"), "No combo detail")
				await _capture("combo_detail", "ComboList")
				_send("detail:close")
				inspected = true
				break
	_expect(inspected, "No unlocked combo")
	_send("back")

func _save(slot: int) -> void:
	_send("open:save")
	_send("slot:select:%d" % slot)
	_send("slot:commit")
	_expect(loader.view["modal"] == "text_input", "Missing save editor")
	_send("modal:confirm", "", "Office_PostRaid")
	_expect(loader.view["feedback"] == "saved:%d" % slot, "Save failed")
	_send("back")

func _campaign(slot: int) -> Dictionary:
	var save: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(profile.path_join("slot_%02d.json" % slot)))
	var progress: Dictionary = save["progress"]
	var state: Dictionary = progress["title_state"]
	return state["campaign"]

func _write_global(path: String, contents: String) -> bool:
	var file: FileAccess = FileAccess.open(path, FileAccess.WRITE)
	if not _check(file != null, "Cannot open test global profile"):
		return false
	var written: bool = file.store_string(contents)
	file.close()
	return _check(written, "Cannot write test global profile")

func _extras() -> void:
	_send("open:option")
	_send("option:keyconfig")
	_expect(_screen() == "KeyConfig", "Missing KeyConfig")
	_send("keyconfig:back")
	_send("open:title")
	_send("modal:confirm")
	_expect(_screen() == "Title", "Expected Title before Extra")
	_expect(not _actions().has("open:extra"), "Expected Extra locked before campaign completion")
	if failed:
		return
	var path: String = profile.path_join("global.json")
	var original: String = FileAccess.get_file_as_string(path)
	var state: Dictionary = JSON.parse_string(original)
	BlueprintData.array(state["unlocked"]).append("extra")
	# Godot parses JSON numbers as floats. Keep the profile's integer fields.
	for key: String in ["next_auto", "ng_plus_carryover"]:
		if state.has(key):
			state[key] = BlueprintData.integer(state[key])
	var globals: Dictionary = state["vars"]
	for key: String in globals:
		globals[key] = BlueprintData.integer(globals[key])
	if not _write_global(path, JSON.stringify(state)):
		return
	loader.audio.stop_all()
	bridge = AoiBridge.new()
	var args: PackedStringArray = OS.get_cmdline_user_args()
	var err: String = bridge.boot("kaitou", args[0], args[1], args[2] if scale_factor == 2 else "", args[3] if scale_factor == 2 else "", false)
	if _check(err.is_empty(), err):
		loader.start(bridge)
		if _check(_screen() == "Logo", "Expected Logo after reboot"):
			_send("logo:skip")
		_expect(_actions().has("open:extra"), "Expected Extra unlocked after reboot")
		if not failed:
			await _extra_screens()
	# The reload phase reuses the play_2x profile.
	var _restored: bool = _write_global(path, original)

func _extra_screens() -> void:
	_send("open:extra")
	await _capture("extramain", "ExtraMain")
	_send("extra:cg")
	_expect(_rows("extra_cgs").size() == 249, "CG list incomplete")
	await _capture("extracg", "ExtraCg")
	_send("back")
	_send("extra:evnt")
	_expect(_rows("extra_evnts").size() == 156, "Event list incomplete")
	await _capture("extraevnt", "ExtraEvnt")
	var unlocked: String = ""
	var locked: String = ""
	for row: Dictionary in _rows("event_page"):
		if BlueprintData.flag(row["enabled"]):
			unlocked = str(row["instance_id"])
		else:
			locked = str(row["instance_id"])
	_expect(not locked.is_empty(), "Missing locked event for rejection test")
	if not locked.is_empty():
		var event: Dictionary = loader.token(locked)
		event["target"] = "extra:evnt_play"
		event["value"] = null
		var result: Dictionary = JSON.parse_string(bridge.dispatch_json(JSON.stringify(event)))
		var diag: Dictionary = result["diag"]
		_expect(not BlueprintData.flag(diag["accepted"]) and diag["reason"] == "item disabled" and result["view"] == loader.view, "Locked event accepted or changed state")
	if not unlocked.is_empty():
		_send("extra:evnt_play", unlocked)
		_expect(_screen() == "MessageWnd" and not BlueprintData.flag(_values().get("save_allowed", true)) and not _actions().has("open:save"), "Expected isolated replay")
		await _streamer("replay")
		await _advance("ExtraEvnt")
	_send("back")
	_send("extra:sound")
	_send("extra:bgm:1")
	await _capture("extrasound", "ExtraSound")
	_send("extra:bgm:stop")
	_send("back")
	_send("extra:hint")
	_expect(_rows("extra_hints").size() == 87, "Hint list incomplete")
	await _capture("extrahint", "ExtraHint")
