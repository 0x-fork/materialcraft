# Keyboard shortcuts

Open **Edit → Preferences → Shortcuts → Application shortcuts**. Search by name, category or key,
select the pencil, then press the replacement. Escape cancels recording. Backspace or
Delete clears the binding. The reset button restores its defaults. Apply keeps the window
open, OK saves and closes, and Cancel drops pending edits. **Node creation shortcuts**
assigns keys for adding individual nodes under the pointer. The **Reference** tab lists
fixed gestures and unavailable actions. **Help → Shortcuts list** also lets you edit shortcuts.

## Default coverage

This checklist follows [Adobe’s published desktop shortcuts](https://experienceleague.adobe.com/en/docs/substance-3d-designer/using/workspace/shortcuts).
Only documented application keys ship as defaults. Other actions can be assigned in Preferences.
Use **Mod** for Ctrl on Windows and Linux, Command on Mac. **Alt** means Option on Mac.
Click the relevant view or tree to give it the keyboard. While editing text, normal text
editing takes priority. A Mac keyboard may require Fn for the function row and Fn+Delete
for forward Delete.

| Where | Keys | Result |
| --- | --- | --- |
| Window | Mod+N, Mod+O, Mod+S | Create a graph, open a package, save |
| Desktop | Mod+Shift+S | Save all packages |
| Window | Mod+Z, Mod+Y | Undo and redo |
| Window | Shift+Space | Expand the panel under the pointer. Repeat to restore the saved layout |
| Rendering | Shift+Escape, Escape, F5 | Suspend or resume, cancel an active cook, clear the evaluation cache |
| Graph | Z, F, F2 | Reset zoom, frame the selection or graph, visit the next pin |
| Graph | Mod+F, Enter, Escape | Find existing nodes by name or type, advance with wraparound, close the search |
| Graph | Space | Add a node. Tab is optional in Graph preferences |
| Graph | Mod+A, Mod+C, Mod+V | Select all, copy, paste |
| Graph | Mod+D, Mod+Shift+D | Duplicate with or without links |
| Graph | Delete, Backspace | Remove, or remove and reconnect compatible links |
| Graph | H, V, S | Put selected nodes in a row or column, or snap them to the configured grid |
| Graph | Mod+E | Edit the embedded graph or open the linked source. Following links can be disabled in Graph preferences |
| Material graph | X, Shift+D, Mod+B | Swap two selected wires, toggle selected nodes, open output export |
| 2D | Z, F, Space | Actual size, fit, toggle tiling |
| 3D | R, Shift+R, F | Restore position, reset the current camera or light, frame |
| 3D | Alt+S, Alt+C | Save or copy a rendered image |
| Explorer | Ctrl+F4 on Windows and Linux or Command+W on Mac | Close the selected package, with the normal unsaved work prompt |
| Explorer | Mod+R | Reload a saved package |
| Explorer | F2, Delete, Enter | Rename or remove a graph or folder, open a graph |

The [reference editing guide](https://experienceleague.adobe.com/en/docs/substance-3d-designer/using/workspace/graph-view/node-finder)
resolves a conflicting Mac entry in the overview. Command+C stays assigned to Copy.

## Mouse and trackpad checks

- On a Mac trackpad, scroll with two fingers to pan the graph and pinch to zoom.
  Scrolling continues to pan during momentum. The same gestures apply in the material,
  function, Pixel Processor, Value Processor, parameter and FX-Map graphs.
- In the graph and 2D view, wheel to zoom or drag vertically with Alt and the right
  button. Shift speeds up zooming. Pan with the middle button or Mod and the right
  button. A plain right click opens the context menu where available.
- In the graph, drag nodes, hold Mod to bypass snapping, or hold Alt while moving
  a frame to leave its contents in place. Mod+click toggles a node. Drag a selection
  box with Mod to add or Shift to subtract.
- On material and function canvases, drag a connected input to move its wire, including with Shift.
  Hold Mod to branch from the same source. Alt+click a port to disconnect its links,
  then try Alt+click on a material graph wire to insert a dot or on a node to preview it.
- In 3D, drag left to orbit, wheel or drag right with Alt to zoom, and drag middle or
  Mod+right to pan. Shift+click selects a mesh. Hold Shift and drag left to orbit the
  first point light, then right to change its distance. Physical Control+Shift+right rotates the
  environment, including on Mac.

## Features without a matching action

There is one evaluation engine and one wire mode. F9, D (dock a node), and the
1/2/3 wire-mode selectors have no switch to operate. The graph supports ordinary
single wires. The editor does not implement dragging a node with the right button
into a viewer or a separate Alt marquee through frame borders. Find searches the
current canvas. Linked graphs open their source. Package reload does not reload a
single resource, and the tree’s rename, remove and open actions do not cover raw
resource files. There is no SBSAR publisher, so Mod+P stays free. Portable material export is a separate action.
