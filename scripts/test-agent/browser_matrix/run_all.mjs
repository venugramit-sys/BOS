import { runAuthNavigationSuite } from './suite_auth_navigation.mjs';
import { runSecurityIdentitySuite } from './suite_security_identity.mjs';
import { runPlatformTenancySuite } from './suite_platform_tenancy.mjs';
import { runMasterSetupSuite } from './suite_master_setup.mjs';
import { runDocumentsOperationsSuite } from './suite_documents_operations.mjs';
import { runObjectLifecycleSuite } from './suite_object_lifecycle.mjs';
import { runPackageProofSuite } from './suite_package_proof.mjs';
import { runStudioAndTriggersDeepSuite } from './suite_studio_and_triggers_deep.mjs';

async function runAllSuites() {
  console.log('\n========================================================================');
  console.log('   BOS AUTOMATED ENTERPRISE BROWSER MATRIX: ALL SUITES EXECUTION');
  console.log('========================================================================\n');

  const overall = {
    totalSuites: 8,
    passedSuites: 0,
    failedSuites: 0,
    passedChecks: [],
    failedChecks: [],
    allSnapshots: []
  };

  const suites = [
    { name: 'Suite 1: Auth, Navigation & Company Access', runner: runAuthNavigationSuite },
    { name: 'Suite 2: Security & Identity Pages', runner: runSecurityIdentitySuite },
    { name: 'Suite 3: Platform & Tenancy Pages', runner: runPlatformTenancySuite },
    { name: 'Suite 4: Master Data & System Setup', runner: runMasterSetupSuite },
    { name: 'Suite 5: Documents & Operations', runner: runDocumentsOperationsSuite },
    { name: 'Suite 6: Object Lifecycle', runner: runObjectLifecycleSuite },
    { name: 'Suite 7: Package Proof', runner: runPackageProofSuite },
    { name: 'Suite 8: Visual Studio, Deep Triggers & E2E Workflows', runner: runStudioAndTriggersDeepSuite }
  ];

  for (const s of suites) {
    try {
      const res = await s.runner();
      overall.passedChecks.push(...res.passed);
      overall.allSnapshots.push(...res.snapshots);
      if (res.failed.length > 0) {
        overall.failedSuites++;
        overall.failedChecks.push(...res.failed);
      } else {
        overall.passedSuites++;
      }
    } catch (err) {
      overall.failedSuites++;
      overall.failedChecks.push({ suite: s.name, error: err.message });
    }
  }

  console.log('\n========================================================================');
  console.log('                      MATRIX EXECUTION SUMMARY');
  console.log('========================================================================');
  console.log(`  Suites Executed : ${overall.totalSuites}`);
  console.log(`  Suites Passed   : ${overall.passedSuites}`);
  console.log(`  Suites Failed   : ${overall.failedSuites}`);
  console.log(`  Checks Passed   : ${overall.passedChecks.length}`);
  console.log(`  Total Snapshots : ${overall.allSnapshots.length}`);
  console.log('------------------------------------------------------------------------');

  if (overall.failedChecks.length > 0) {
    console.error('FAILED CHECKS:');
    console.table(overall.failedChecks);
    process.exit(1);
  } else {
    console.log('🎉 ALL MATRIX TEST SUITES PASSED FLAWLESSLY WITH ZERO FAILURES!');
    process.exit(0);
  }
}

runAllSuites();
