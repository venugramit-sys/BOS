import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  PAGE_CATEGORIES,
  PAGE_TEMPLATES,
  getTemplatesForPageType,
  getTemplateById,
  generatePageSource,
  extractTemplatePreview
} from './pageTemplateCatalog.js';

describe('pageTemplateCatalog', () => {
  it('loads a non-empty array of templates and valid categories', () => {
    assert.ok(PAGE_CATEGORIES.length >= 6);
    assert.ok(PAGE_TEMPLATES.length >= 18);
  });

  it('ensures every template has all mandatory properties and non-empty source', () => {
    for (const t of PAGE_TEMPLATES) {
      assert.ok(t.id, 'template must have id');
      assert.ok(t.title, `template ${t.id} must have title`);
      assert.ok(t.category, `template ${t.id} must have category`);
      assert.ok(t.pageType, `template ${t.id} must have pageType`);
      assert.ok(t.archetype, `template ${t.id} must have archetype`);
      assert.ok(t.description, `template ${t.id} must have description`);
      assert.ok(Array.isArray(t.highlights) && t.highlights.length > 0, `template ${t.id} must have highlights`);
      assert.ok(typeof t.source === 'string' && t.source.length > 50, `template ${t.id} must have source code`);
      // Must start with `page <Name> {`
      assert.match(t.source, /^page\s+\w+\s*\{/m, `template ${t.id} source must start with page declaration`);
    }
  });

  it('filters templates by pageType accurately (case-insensitive)', () => {
    const dialogs = getTemplatesForPageType('StandardDialog');
    assert.ok(dialogs.length >= 4);
    assert.ok(dialogs.some((t) => t.id === 'glassmorphism-login'));
    assert.ok(dialogs.some((t) => t.id === 'mfa-otp-step-up-login'));
    assert.ok(dialogs.some((t) => t.id === 'kiosk-pin-lockscreen'));
    assert.ok(dialogs.some((t) => t.id === 'passkey-webauthn-login'));

    const roleCenters = getTemplatesForPageType('rolecenter');
    assert.ok(roleCenters.length >= 1);
    assert.equal(roleCenters[0].id, 'executive-dashboard-template');

    const documents = getTemplatesForPageType('Document');
    assert.ok(documents.length >= 1);
    assert.equal(documents[0].id, 'document-checkout-template');
  });

  it('retrieves template by ID', () => {
    const hero = getTemplateById('split-hero-login');
    assert.ok(hero);
    assert.equal(hero.pageType, 'NavigatePage');
    assert.equal(hero.badge, 'Enterprise');

    const missing = getTemplateById('nonexistent-id');
    assert.equal(missing, null);
  });

  it('generates page source with customized target name while preserving body', () => {
    const t = getTemplateById('glassmorphism-login');
    assert.ok(t);
    const customized = generatePageSource(t, 'CustomLoginPage');
    assert.match(customized, /^page CustomLoginPage \{/m);
    assert.match(customized, /pageType = StandardDialog;/);
    assert.match(customized, /field\(username\)/);

    // Fallback when target name is empty
    const fallback = generatePageSource(t, '');
    assert.match(fallback, /^page GlassmorphismLogin \{/m);
  });

  it('extracts an apply preview that mirrors template source structure', () => {
    const glass = getTemplateById('glassmorphism-login');
    const glassPreview = extractTemplatePreview(generatePageSource(glass, 'LoginPage'));
    assert.equal(glassPreview.pageType, 'StandardDialog');
    assert.equal(glassPreview.caption, 'Welcome to BOS');
    assert.equal(glassPreview.hideDialogChrome, true);
    assert.equal(glassPreview.footerActions.length, 0);
    assert.equal(glassPreview.cards.length, 0);
    assert.ok(glassPreview.bodyNodes.some((n) => n.type === 'label' && /Welcome to BOS/i.test(n.caption)));
    assert.ok(glassPreview.bodyNodes.some((n) => n.type === 'actionRow' && n.actions.some((a) => a.caption === 'Password')));
    assert.ok(glassPreview.bodyNodes.some((n) => n.type === 'field' && n.name === 'username'));
    assert.ok(glassPreview.bodyNodes.some((n) => n.type === 'action' && n.caption === 'Sign In' && n.variant === 'primary'));
    assert.ok(!glassPreview.bodyNodes.some((n) => n.name === 'email' || n.name === 'otpCode'));
    assert.ok(!glassPreview.bodyNodes.some((n) => /Magic/i.test(n.caption || '') && n.type === 'action'));

    const mini = getTemplateById('minimalist-saas-card-login');
    const miniPreview = extractTemplatePreview(generatePageSource(mini, 'LoginPage'));
    assert.equal(miniPreview.hideDialogChrome, true);
    assert.equal(miniPreview.footerActions.length, 0);
    assert.ok(miniPreview.bodyNodes.some((n) => n.type === 'label' && /Sign in to Workspace/i.test(n.caption)));
    assert.ok(miniPreview.bodyNodes.some((n) => n.type === 'actionRow' && n.actions.length === 2));
    assert.ok(miniPreview.bodyNodes.some((n) => n.type === 'action' && n.variant === 'ink'));
  });

  it('every catalog template yields a usable apply preview from its own source', () => {
    for (const t of PAGE_TEMPLATES) {
      const preview = extractTemplatePreview(t.source);
      assert.ok(preview.pageType, `${t.id} preview pageType`);
      assert.ok(preview.caption, `${t.id} preview caption`);
    }
  });

  it('extracts repeaters and groups for List and Card templates faithfully', () => {
    const listTpl = getTemplateById('standard-entity-list');
    const listPreview = extractTemplatePreview(listTpl.source);
    assert.equal(listPreview.pageType, 'List');
    assert.ok(listPreview.repeaters?.length > 0, 'Must extract repeater');
    assert.equal(listPreview.repeaters[0].name, 'MainList');
    assert.ok(listPreview.repeaters[0].columns.some((c) => c.name === 'code'));
    assert.ok(listPreview.bodyNodes.some((n) => n.type === 'repeater'));

    const cardTpl = getTemplateById('standard-entity-card');
    const cardPreview = extractTemplatePreview(cardTpl.source);
    assert.equal(cardPreview.pageType, 'Card');
    assert.ok(cardPreview.groups?.length > 0, 'Must extract groups / FastTabs');
    assert.equal(cardPreview.groups[0].name, 'General');
    assert.ok(cardPreview.groups[0].fields.some((f) => f.name === 'code'));
    assert.ok(cardPreview.bodyNodes.some((n) => n.type === 'group'));
  });

  it('correctly classifies template objects via isTemplateObject', async () => {
    const { isTemplateObject } = await import('./pageTemplateCatalog.js');
    assert.equal(isTemplateObject({ name: 'SplitHeroLogin', object_type: 'page' }), true);
    assert.equal(isTemplateObject({ name: 'GlassmorphismLogin', object_type: 'page' }), true);
    assert.equal(isTemplateObject({ name: 'SetupWizardTemplate', object_type: 'page' }), true);
    assert.equal(isTemplateObject({ name: 'LoginTemplates', object_type: 'feature' }), true);
    assert.equal(isTemplateObject({ name: 'MyPage', sub_type: 'template', object_type: 'page' }), true);
    assert.equal(isTemplateObject({ name: 'CustomerCard', object_type: 'page', feature: 'LoginTemplates' }), true);

    // Business objects must NOT be flagged as templates
    assert.equal(isTemplateObject({ name: 'Company', object_type: 'table' }), false);
    assert.equal(isTemplateObject({ name: 'LoginPage', object_type: 'page', feature: 'UserAuth' }), false);
    assert.equal(isTemplateObject({ name: 'UserList', object_type: 'page', feature: 'UserManagement' }), false);
    assert.equal(isTemplateObject({ name: 'EmailTemplateList', object_type: 'page' }), false);
    assert.equal(isTemplateObject({ name: 'EmailTemplate', object_type: 'table' }), false);
  });

  it('validates vibrant-gradient-hub-login fidelity and dual page-type compatibility', () => {
    const hub = getTemplateById('vibrant-gradient-hub-login');
    assert.ok(hub, 'vibrant-gradient-hub-login template must exist');
    assert.equal(hub.category, 'auth');
    assert.equal(hub.pageType, 'NavigatePage');
    assert.ok(hub.supportedPageTypes.includes('NavigatePage'));
    assert.ok(hub.supportedPageTypes.includes('StandardDialog'));

    // Compatible with both NavigatePage and StandardDialog targets
    const navTemplates = getTemplatesForPageType('NavigatePage');
    assert.ok(navTemplates.some((t) => t.id === 'vibrant-gradient-hub-login'));

    const dialogTemplates = getTemplatesForPageType('StandardDialog');
    assert.ok(dialogTemplates.some((t) => t.id === 'vibrant-gradient-hub-login'));

    // Preview extraction
    const preview = extractTemplatePreview(hub.source);
    assert.equal(preview.isGradientHub, true);
    assert.equal(preview.caption, 'Create an account');
    assert.equal(preview.heroSubtitle, 'You can easily');
    assert.equal(preview.heroTitle, 'Get access your personal hub for clarity and productivity');

    // Dynamic generation adapts pageType
    const asDialog = generatePageSource(hub, 'MyLogin', 'StandardDialog');
    assert.match(asDialog, /^page MyLogin \{/m);
    assert.match(asDialog, /pageType = StandardDialog;/);

    const asNav = generatePageSource(hub, 'MyPortal', 'NavigatePage');
    assert.match(asNav, /^page MyPortal \{/m);
    assert.match(asNav, /pageType = NavigatePage;/);
  });

  it('all 21 auth templates satisfy zero-mock, publicAccess, and multi-PageType contracts', () => {
    const authTemplates = PAGE_TEMPLATES.filter((t) => t.category === 'auth');
    assert.equal(authTemplates.length, 21, 'expected 21 auth templates including smart-identifier-hrd-login');
    assert.ok(
      authTemplates.some((t) => t.id === 'smart-identifier-hrd-login'),
      'smart-identifier-hrd-login flagship template must exist'
    );

    const forbidden = [
      'Boss' + '@123',
      'AuthenticateGoogle',
      'EmergencyDeveloperOverride',
      'VerifyPasskeyAssertion',
      'farazhaidet'
    ];

    for (const tpl of authTemplates) {
      assert.match(tpl.source, /\bpublicAccess\s*=\s*true\s*;/, `${tpl.id} must declare publicAccess = true;`);
      assert.ok(Array.isArray(tpl.supportedPageTypes), `${tpl.id} must declare supportedPageTypes`);
      for (const reqType of ['StandardDialog', 'NavigatePage', 'Card']) {
        assert.ok(
          tpl.supportedPageTypes.includes(reqType),
          `${tpl.id} must support ${reqType}`
        );
      }
      for (const bad of forbidden) {
        assert.equal(
          tpl.source.includes(bad),
          false,
          `${tpl.id} must not contain mock/legacy symbol '${bad}'`
        );
      }
    }
  });
});
