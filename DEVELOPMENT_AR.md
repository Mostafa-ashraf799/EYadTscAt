# الكود وطريقة التشغيل

| المجلد | اللي فيه |
|---|---|
| `eyadtscat/` | كود الشبكة (v0.10)، وتفاصيله في `README.md` جواه |
| `eyabt/` | النسخة من EYabT اللي الشبكة اتبنت واتجربت عليها |
| `sakmt/` | نواة Sakmt (GPL-3.0) من غير مجلد `engines` |
| `docs/` | حالة المشروع |

## التشغيل (Linux أو macOS، ومعاك Rust)

    ./run.sh test                 # تجربة كاملة على جهاز واحد
    ./run.sh reconnect            # الأجهزة بترجع تتصل بعد ما الاتصال يقع
    ./run.sh ai model.gguf        # مهمة ذكاء اصطناعي بنواة Sakmt
    ./run.sh host                 # جهازين: على الأول
    ./run.sh join IP BRIDGE CO    # على التاني
    ./run.sh run WORKER_ID        # على الأول في نافذة تانية

## محرك colibri وتقسيم موديل كبير

    ./get-engines.sh              # بينزل sakmt/engines

بعدها `coli serve` ينفع يبقى محرك لجهاز الشغل، و`eyadtscat/scripts/split-model.sh`
بيقسم موديل واحد على أجهزتك.

**تحذير:** الاتصال بين أجهزة التقسيم من غير تشفير ولا كلمة سر. شبكتك الخاصة بس.
