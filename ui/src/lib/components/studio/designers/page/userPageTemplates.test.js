import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  USER_TEMPLATE_FORMAT,
  buildTemplatePack,
  normalizeTemplate,
  parseTemplatePack,
  templateFromPageSource,
  validateTemplate
} from './userPageTemplates.js';

const SAMPLE_SOURCE = `page DemoLogin {
    pageType = StandardDialog;
    caption = "Demo Login";
    showHeader = false;
    showFooter = false;

    layout {
        area(Content) {
            field(username) {
                placeholder = "user";
            }
        }
    }
}`;

describe('userPageTemplates', () => {
  it('validates and normalizes a catalog-shaped template', () => {
    const t = normalizeTemplate({
      id: 'My Cool Template!',
      title: 'My Cool Template',
      category: 'auth',
      pageType: 'StandardDialog',
      archetype: 'Custom',
      description: 'A demo',
      highlights: ['One'],
      source: SAMPLE_SOURCE
    });
    assert.equal(t.id, 'my-cool-template');
    assert.equal(t.userOwned, true);
    assert.equal(validateTemplate(t).ok, true);
  });

  it('builds a round-trippable pack and parses .bos source', () => {
    const fromBos = parseTemplatePack(SAMPLE_SOURCE);
    assert.equal(fromBos.length, 1);
    assert.match(fromBos[0].source, /^page DemoLogin/);

    const pack = buildTemplatePack(fromBos);
    assert.equal(pack.format, USER_TEMPLATE_FORMAT);
    assert.equal(pack.version, 1);

    const roundTrip = parseTemplatePack(JSON.stringify(pack));
    assert.equal(roundTrip.length, 1);
    assert.equal(roundTrip[0].defaultPageName, 'DemoLogin');
  });

  it('creates a template from the current page source', () => {
    const t = templateFromPageSource(SAMPLE_SOURCE, { title: 'Saved Demo', category: 'auth' });
    assert.equal(t.title, 'Saved Demo');
    assert.equal(t.pageType, 'StandardDialog');
    assert.equal(t.category, 'auth');
  });
});
