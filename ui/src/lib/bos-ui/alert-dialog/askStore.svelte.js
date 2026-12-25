// @ts-check

/**
 * @typedef {Object} AskDialogOptions
 * @property {string} title - Dialog title
 * @property {string} [description] - Dialog description / message
 * @property {'default' | 'info' | 'warning' | 'danger' | 'destructive' | 'success'} [tone] - Semantic tone
 * @property {'sm' | 'md' | 'lg' | 'xl'} [size] - Dialog size
 * @property {string} [confirmLabel] - Label for primary action
 * @property {string} [cancelLabel] - Label for cancel action
 * @property {'primary' | 'destructive' | 'secondary'} [confirmVariant] - Variant of confirm button
 * @property {boolean} [showCancel] - Whether to show the cancel button
 * @property {boolean} [showClose] - Whether to show the X close button
 * @property {string} [requireMatch] - Confirmation word required to enable confirm button
 * @property {string} [checkboxLabel] - Checkbox confirmation required to enable confirm button
 * @property {Object} [input] - Optional input prompt config
 * @property {'text' | 'textarea' | 'password' | 'number'} [input.type] - Input type
 * @property {string} [input.label] - Input label
 * @property {string} [input.placeholder] - Input placeholder
 * @property {string} [input.defaultValue] - Initial value
 * @property {boolean} [input.required] - Required field flag
 * @property {(val: string) => string | boolean | null} [input.validate] - Input validator
 * @property {Array<{ label: string, value: any, variant?: string, icon?: any }>} [actions] - Extra actions
 */

class AskStore {
  /** @type {(AskDialogOptions & { open: boolean, resolve: (val: any) => void }) | null} */
  currentPrompt = $state(null);

  /**
   * Prompts the user with an Ask Dialog and resolves to user's answer/input.
   * Resolves false / null if cancelled.
   *
   * @param {string | AskDialogOptions} questionOrOptions
   * @returns {Promise<any>}
   */
  ask(questionOrOptions) {
    const opts = typeof questionOrOptions === "string"
      ? { title: "Please Confirm", description: questionOrOptions }
      : questionOrOptions;

    return new Promise((resolve) => {
      this.currentPrompt = {
        title: opts.title || "Please Confirm",
        description: opts.description || "",
        tone: opts.tone || "default",
        size: opts.size || "md",
        confirmLabel: opts.confirmLabel ?? "Confirm",
        cancelLabel: opts.cancelLabel ?? "Cancel",
        confirmVariant: opts.confirmVariant,
        showCancel: opts.showCancel ?? true,
        showClose: opts.showClose ?? false,
        requireMatch: opts.requireMatch || "",
        checkboxLabel: opts.checkboxLabel || "",
        input: opts.input,
        actions: opts.actions || [],
        open: true,
        resolve: (val) => {
          this.currentPrompt = null;
          resolve(val);
        }
      };
    });
  }

  /**
   * Closes the active prompt immediately
   * @param {any} [returnValue=false]
   */
  close(returnValue = false) {
    if (this.currentPrompt) {
      const resolver = this.currentPrompt.resolve;
      this.currentPrompt = null;
      resolver(returnValue);
    }
  }
}

export const askStore = new AskStore();

/**
 * Imperative helper function: `await ask(...)`
 * @param {string | AskDialogOptions} questionOrOptions
 * @returns {Promise<any>}
 */
export const ask = (questionOrOptions) => askStore.ask(questionOrOptions);
