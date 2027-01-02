extends "res://common/AoiViewportShell.gd"

var note_dialog: ConfirmationDialog
var note: LineEdit
const BoardView = preload("res://titles/maken/battle_map.gd")
var board: BoardView

func _init() -> void:
	title_id = "maken"
	default_keys = [KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_Q, KEY_E, KEY_ENTER, KEY_ESCAPE, KEY_CTRL, KEY_O]
	key_actions = ["nav:up", "nav:down", "nav:left", "nav:right", "nav:l", "nav:r", "confirm", "cancel", "skip_hold", "open:option"]
	confirm_actions = ["advance", "logo:skip"]
	active_tick_screens = ["Logo"]

func _key_action(code: Key, bindings: Array) -> String:
	var action: String = super._key_action(code, bindings)
	if not action.is_empty():
		return action
	match code:
		KEY_S: return "open:save"
		KEY_L: return "open:load"
		KEY_B: return "open:log"
		KEY_A: return "ui:auto"
		KEY_R: return "voice:repeat"
		KEY_H: return "ui:hide_box"
	return ""

func _key_pressed(code: Key) -> bool:
	var values: Dictionary = loader.view["values"]
	var action: String = _key_action(code, BlueprintData.array(values.get("key_bindings", [])))
	var focused: Control = get_viewport().gui_get_focus_owner()
	if focused != null and not loader.is_ancestor_of(focused):
		return super._key_pressed(code)
	if action == "confirm" and focused is AoiSpriteButton:
		var button: AoiSpriteButton = focused as AoiSpriteButton
		if not button.disabled and button.action.is_valid():
			button.action.call()
			return true
	if not action.begins_with("nav:"):
		return super._key_pressed(code)
	var next: Control
	if focused == null:
		next = loader.find_next_valid_focus()
	else:
		match action:
			"nav:up": next = focused.find_valid_focus_neighbor(SIDE_TOP)
			"nav:down": next = focused.find_valid_focus_neighbor(SIDE_BOTTOM)
			"nav:left": next = focused.find_valid_focus_neighbor(SIDE_LEFT)
			"nav:right": next = focused.find_valid_focus_neighbor(SIDE_RIGHT)
			"nav:l": next = focused.find_prev_valid_focus()
			"nav:r": next = focused.find_next_valid_focus()
	if next == null or not loader.is_ancestor_of(next):
		return false
	next.grab_focus()
	return true

func _sync_page() -> void:
	super._sync_page()
	var values: Dictionary = loader.view["values"]
	if values.has("board"):
		if not board:
			board = BoardView.new()
			add_child(board)
			move_child(board, 0)
		board.bind(loader, BlueprintData.dict(values["board"]))
	elif board:
		board.hide()
		board.queue_free()
		board = null
	for key: String in BlueprintData.dict(loader.view["tracks"]):
		var portrait: Control = loader.get_node_or_null(NodePath(key)) as Control
		if portrait != null:
			portrait.scale = Vector2.ONE * BlueprintData.number(values.get("track_scale:" + key, 1.0))
	if loader.view["modal"] != "note":
		if note_dialog:
			note_dialog.hide()
		return
	if not note_dialog:
		note_dialog = ConfirmationDialog.new()
		note_dialog.title = "Save note"
		note = LineEdit.new()
		note.max_length = 128
		note.custom_minimum_size.x = 420
		note_dialog.add_child(note)
		add_child(note_dialog)
		var _connection0: int = note_dialog.confirmed.connect(_save)
		var _connection1: int = note_dialog.canceled.connect(func() -> void: loader.send("modal:cancel"))
		var _connection2: int = note.text_submitted.connect(func(_text: String) -> void: _save())
	if not note_dialog.visible:
		note.clear()
		note_dialog.popup_centered()
		note.grab_focus()

func _save() -> void:
	loader.send("save:confirm", note.text)

func _ready() -> void:
	if not auto_boot:
		return
	var args: PackedStringArray = OS.get_cmdline_user_args()
	var error: String
	if args.is_empty():
		error = boot_portable(OS.get_executable_path().get_base_dir())
	else:
		error = boot_shell(
			args[0] if args.size() > 0 else "",
			args[1] if args.size() > 1 else OS.get_user_data_dir().path_join(title_id),
			args[2] if args.size() > 2 else "",
			args[3] if args.size() > 3 else "",
			args.size() > 4 and args[4] == "1",
		)
	if not error.is_empty():
		push_error("Boot failed: " + error)
