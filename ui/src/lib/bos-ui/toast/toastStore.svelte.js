class ToastStore {
  items = $state([]);

  /**
   * @param {{ tone?: 'info' | 'success' | 'warning' | 'danger', title?: string, description?: string, timeout?: number }} toast
   * @returns {string}
   */
  push(toast) {
    const title = toast.title || "";
    const description = toast.description || "";
    const dup = this.items.find(
      (t) => t.title === title && t.description === description
    );
    if (dup) return dup.id;
    const id = crypto.randomUUID();
    this.items = [
      ...this.items,
      {
        id,
        tone: toast.tone || "info",
        title,
        description,
        timeout: toast.timeout ?? 4000
      }
    ];
    return id;
  }

  /** Alias used by Studio callers (`toastStore.add`). */
  add(toast) {
    return this.push(toast);
  }

  /**
   * @param {'info' | 'success' | 'warning' | 'danger'} tone
   * @param {string | { title?: string, description?: string, timeout?: number }} titleOrToast
   * @param {string} [description]
   * @param {number} [timeout]
   * @returns {string}
   */
  _pushTone(tone, titleOrToast, description, timeout) {
    if (titleOrToast && typeof titleOrToast === "object") {
      return this.push({ ...titleOrToast, tone });
    }
    return this.push({
      tone,
      title: String(titleOrToast ?? ""),
      description: description || "",
      timeout,
    });
  }

  success(titleOrToast, description, timeout) {
    return this._pushTone("success", titleOrToast, description, timeout);
  }

  warning(titleOrToast, description, timeout) {
    return this._pushTone("warning", titleOrToast, description, timeout);
  }

  danger(titleOrToast, description, timeout) {
    return this._pushTone("danger", titleOrToast, description, timeout);
  }

  error(titleOrToast, description, timeout) {
    return this._pushTone("danger", titleOrToast, description, timeout);
  }

  info(titleOrToast, description, timeout) {
    return this._pushTone("info", titleOrToast, description, timeout);
  }

  dismiss(id) {
    this.items = this.items.filter((item) => item.id !== id);
  }
}

export const toastStore = new ToastStore();
