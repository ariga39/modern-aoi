class_name CaptureDriver
extends RefCounted

static func capture(loader: BlueprintLoader, path: String, dimensions: Vector2i) -> bool:
	var window: Window = loader.get_window()
	window.size = dimensions
	var headless: bool = DisplayServer.get_name() == "headless"
	for i: int in 120:
		await loader.get_tree().process_frame
		if not headless:
			await RenderingServer.frame_post_draw
		if loader.pending == 0 and (headless or window.get_texture().get_size() == Vector2(dimensions)):
			break
	if loader.pending != 0 or (not headless and not _save_png(window, dimensions, path)):
		return false
	var geometry: Array = JSON.parse_string(loader.dump_visible_geometry_json())
	var ink: Array[Dictionary] = []
	for record: Dictionary in geometry:
		if not BlueprintData.flag(record["visible"]):
			continue
		var node: Control = loader.get_node(NodePath(str(record["path"]))) as Control
		var height: float
		if node is RichTextLabel:
			height = (node as RichTextLabel).get_content_height()
		elif node is Label:
			var label: Label = node as Label
			var lines: int = label.get_line_count()
			height = label.get_theme_constant("line_spacing") * maxi(0, lines - 1)
			for line: int in lines:
				height += label.get_line_height(line)
		else:
			continue
		ink.append({"path":record["path"], "box_h":node.size.y, "content_h":height, "ink_fits":height <= node.size.y})
	var visible_text: Array[String] = []
	for child: Node in loader.find_children("*","Control",true,false):
		var control: Control = child as Control
		if not control.is_visible_in_tree() or not loader.get_global_rect().encloses(control.get_global_rect()):
			continue
		var parent: Control = control.get_parent_control()
		var shown: bool = loader.view["modal"] == null
		while parent:
			if parent is AoiNineSlicePopup:
				shown = true
			if parent.clip_contents and not parent.get_global_rect().encloses(control.get_global_rect()):
				shown = false
				break
			parent = parent.get_parent_control()
		if shown:
			if control is Label:
				visible_text.append((control as Label).text)
			elif control is RichTextLabel:
				visible_text.append((control as RichTextLabel).get_parsed_text())
			elif control is LineEdit:
				visible_text.append((control as LineEdit).text)
	var outputs: Dictionary = {
		"geometry": geometry, "view": loader.view, "blueprint": loader.blueprint, "ink": ink,
		"player": {"image":null if headless else path.get_file() + ".png", "text":visible_text},
	}
	for suffix: String in outputs:
		var file: FileAccess = FileAccess.open(path + "." + suffix + ".json", FileAccess.WRITE)
		if not file or not file.store_string(JSON.stringify(outputs[suffix])):
			return false
		file.close()
	return true

static func _save_png(window: Window, dimensions: Vector2i, path: String) -> bool:
	var image: Image = window.get_texture().get_image()
	if not image or image.get_size() != dimensions or image.is_invisible():
		return false
	var copy: Image = image.duplicate() as Image
	copy.resize(32, 18)
	for x: int in 32:
		for y: int in 18:
			if copy.get_pixel(x, y) != copy.get_pixel(0, 0):
				return image.save_png(path + ".png") == OK
	return false
