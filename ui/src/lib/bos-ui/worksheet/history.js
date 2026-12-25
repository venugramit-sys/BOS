/**
 * WorksheetHistory — High-performance in-memory transaction stack for spreadsheet operations.
 * Tracks single-cell edits, drag-fill extensions, and clipboard paste batches.
 */

export class WorksheetHistory {
  /**
   * @param {number} [limit=50]
   */
  constructor(limit = 50) {
    /** @type {Array<any>} */
    this.undoStack = [];
    /** @type {Array<any>} */
    this.redoStack = [];
    this.limit = limit;
  }

  /**
   * Pushes a new action onto the undo stack and clears redo history.
   * @param {any} action
   */
  push(action) {
    if (!action) return;
    this.undoStack.push(action);
    if (this.undoStack.length > this.limit) {
      this.undoStack.shift();
    }
    this.redoStack = [];
  }

  /**
   * Pops the latest action to undo and records it on the redo stack.
   * @returns {any | null}
   */
  undo() {
    if (!this.canUndo) return null;
    const action = this.undoStack.pop();
    this.redoStack.push(action);
    return action;
  }

  /**
   * Pops the latest action from redo and restores it on the undo stack.
   * @returns {any | null}
   */
  redo() {
    if (!this.canRedo) return null;
    const action = this.redoStack.pop();
    this.undoStack.push(action);
    return action;
  }

  get canUndo() {
    return this.undoStack.length > 0;
  }

  get canRedo() {
    return this.redoStack.length > 0;
  }

  clear() {
    this.undoStack = [];
    this.redoStack = [];
  }
}
