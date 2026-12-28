// SPDX-License-Identifier: MIT
pragma solidity 0.8.33;

function start(uint256 by) pure { if (by > 1) step1(); }
function step1() pure { step2(); step2(); }
function step2() pure { step3(); step3(); }
function step3() pure { step4(); step4(); }
function step4() pure { step5(); step5(); }
function step5() pure { step6(); step6(); }
function step6() pure { step7(); step7(); }
function step7() pure { step8(); step8(); }
function step8() pure { step9(); step9(); }
function step9() pure { step10(); step10(); }
function step10() pure { step11(); step11(); }
function step11() pure { step12(); step12(); }
function step12() pure { step13(); step13(); }
function step13() pure { step14(); step14(); }
function step14() pure { step15(); step15(); }
function step15() pure { step16(); step16(); }
function step16() pure { step17(); step17(); }
function step17() pure { step18(); step18(); }
function step18() pure { step19(); step19(); }
function step19() pure { step20(); step20(); }
function step20() pure { step21(); step21(); }
function step21() pure { step22(); step22(); }
function step22() pure { step23(); step23(); }
function step23() pure { step24(); step24(); }
function step24() pure { step25(); step25(); }
function step25() pure { step26(); step26(); }
function step26() pure { step27(); step27(); }
function step27() pure { step28(); step28(); }
function step28() pure { step29(); step29(); }
function step29() pure { step30(); step30(); }
function step30() pure { step31(); step31(); }
function step31() pure { step32(); step32(); }
function step32() pure { step33(); step33(); }
function step33() pure { step34(); step34(); }
function step34() pure { step35(); step35(); }
function step35() pure { step36(); step36(); }
function step36() pure { step37(); step37(); }
function step37() pure { step38(); step38(); }
function step38() pure { step39(); step39(); }
function step39() pure { step40(); step40(); }
function step40() pure {}

function many(uint256 by) pure { if (by > 5) { require(by > 6); } }
