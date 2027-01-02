extends "res://tests/test_kaitou_full_game.gd"

## Run finish_1x, restart_1x and reload_1x in separate processes with one
## initially empty profile. Omit the suffix for a translated 2x installation.

func _exercise_profile() -> void:
	var args: PackedStringArray = OS.get_cmdline_user_args()
	if args.size() == 6 and args[5].begins_with("finish"):
		var directory: String = args[1].path_join("kaitou")
		if DirAccess.dir_exists_absolute(directory) and not _check(DirAccess.get_files_at(directory).is_empty(), "Expected a fresh profile"):
			return
	await super._exercise_profile()

func _exercise() -> void:
	match phase.trim_suffix("_1x"):
		"finish":
			_finish()
		"restart":
			await _restart()
		"reload":
			_send("open:load")
			_send("slot:select:3")
			_send("slot:commit")
			if not _check(_screen() == "OfficeWnd", "Next cycle load failed"):
				return
			_save(4)
			_expect(not _campaign(3).is_empty() and _campaign(3) == _campaign(4), "Cold campaign mismatch")
		_:
			_expect(false, "Unknown player path phase")
	if not failed:
		print("PLAYER_PATH_PASS ", phase)

func _flush_view() -> void:
	if not pending_view.is_empty():
		loader.render(pending_view)
		pending_view = {}

func _finish() -> void:
	if not _check(not _actions().has("open:extra"), "Extras already open"):
		return
	pending_view = loader.view
	_send("route:new_game")
	var weeks: int = 0
	var rankings: int = 0
	for _step: int in 12000:
		if failed or _screen() == "Title":
			break
		match _screen():
			"OfficeWnd":
				weeks += 1
				_send("office:prepara" if weeks <= 2 else "office:raid")
			"PreparaWnd":
				_send("prepara:pick:1")
				_send("modal:confirm")
			"OfficeMapView":
				_send("map:confirm")
			"InfiltrationWnd":
				_send("raid:retreat")
			"BuildResult":
				_send("raid:finish")
			"CalendarTransition":
				_send("calendar:confirm")
			"RankingWnd":
				rankings += 1
				_send("ranking:close")
			"MessageWnd":
				if _rows("choices").is_empty():
					_send("advance")
				else:
					_send("choose", _first("choices"))
			_:
				_expect(false, "Unexpected campaign screen " + _screen())
	_flush_view()
	_expect(weeks > 2 and rankings == 5 and _screen() == "Title" and _actions().has("open:extra"), "Campaign did not finish naturally")
	print("PLAYER_PATH weeks=", weeks, " rankings=", rankings)

func _profile_hashes() -> Dictionary:
	var hashes: Dictionary = {}
	for file: String in DirAccess.get_files_at(profile):
		hashes[file] = FileAccess.get_sha256(profile.path_join(file))
	return hashes

func _restart() -> void:
	_send("open:extra")
	_send("extra:evnt_b")
	if not _check(_screen() == "ExtraEvnt", "Missing earned gallery"):
		return
	var page: Array = _rows("event_page")
	if not _check(page.size() >= 6 and BlueprintData.flag(page[5]["enabled"]) and not BlueprintData.flag(page[1]["enabled"]), "Expected earned and locked events"):
		return
	var before: Dictionary = _profile_hashes()
	var event: Dictionary = loader.token(str(page[1]["instance_id"]))
	event["target"] = "extra:evnt_play"
	event["value"] = null
	var result: Dictionary = JSON.parse_string(bridge.dispatch_json(JSON.stringify(event)))
	var diag: Dictionary = result["diag"]
	if not _check(not BlueprintData.flag(diag["accepted"]) and diag["reason"] == "item disabled" and result["view"] == loader.view, "Locked replay changed state"):
		return
	_send("extra:evnt_play", str(page[5]["instance_id"]))
	if not _check(_screen() == "MessageWnd" and not _actions().has("open:save") and not str(_values().get("dialogue", "")).is_empty(), "Missing replay presentation"):
		return
	await _capture("earned", "MessageWnd")
	await _advance("ExtraEvnt")
	if not _check(page == _rows("event_page") and before == _profile_hashes(), "Replay changed gallery or profile"):
		return
	_send("back")
	_send("back")
	_send("route:new_game")
	var choices: int = 0
	for _step: int in 800:
		if failed or _screen() == "OfficeWnd":
			break
		if _screen() == "CalendarTransition":
			_send("calendar:confirm")
		elif _rows("choices").is_empty():
			_send("advance")
		else:
			var index: int = 1 if choices == 0 else 0
			if not _check(_rows("choices").size() > index, "Mode or bonus option missing"):
				return
			_send("choose", str(_rows("choices")[index]["instance_id"]))
			choices += 1
	if not _check(choices == 2 and _screen() == "OfficeWnd" and str(_values().get("carryover_p_str", "0")).to_int() > 0, "Next cycle bonus missing"):
		return
	_send("office:prepara")
	await _advance("PreparaWnd")
	_send("prepara:pick:1")
	_send("modal:confirm")
	calendar_seen = true
	await _advance("OfficeWnd")
	if failed:
		return
	_save(3)
	var campaign: Dictionary = _campaign(3)
	_expect(BlueprintData.integer(campaign["week"]) == 2 and BlueprintData.integer(campaign["prepara_stock"][1]) > 0 and BlueprintData.integer(campaign["carryover_points"]) > 0, "Missing next cycle action")
