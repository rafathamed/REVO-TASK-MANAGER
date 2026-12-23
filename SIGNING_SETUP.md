# إعداد مفاتيح تحديث REVO

لا تستخدم REVO مفاتيح توقيع Argus الأصلية. قبل نشر أول إصدار موقّع، أنشئ
زوج مفاتيح خاصاً بالمشروع. المفتاح الخاص يبقى لديك ولا يُرفع إلى المستودع.

## 1. إنشاء مفاتيح minisign على جهازك

ثبّت أداة minisign الرسمية، ثم افتح PowerShell داخل مجلد آمن خارج المستودع:

```powershell
minisign -G -s revo-update.key -p revo-update.pub
```

اختر كلمة مرور قوية للمفتاح الخاص واحتفظ بنسخة احتياطية آمنة منه.

## 2. تجهيز المفتاح العام

حوّل ملف المفتاح العام إلى Base64:

```powershell
$pub = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\revo-update.pub"))
$pub
```

ضع النص الناتج في الحقل resources/app.json التالي:

```json
"updater": {
  "pubkey": "ضع_النص_هنا",
  "pqPubkeys": [],
  "pqRequired": false
}
```

لا تضع المفتاح الخاص في resources/app.json أو أي ملف داخل المستودع.

## 3. إضافة أسرار GitHub

في المستودع افتح Settings ثم Secrets and variables ثم Actions، وأنشئ:

- REVO_SIGNING_PRIVATE_KEY: محتوى ملف revo-update.key بعد تحويل الملف كله إلى Base64.
- REVO_SIGNING_PRIVATE_KEY_PASSWORD: كلمة المرور التي اخترتها للمفتاح.

لتحويل المفتاح الخاص إلى Base64 في PowerShell:

```powershell
$secret = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\revo-update.key"))
$secret
```

انسخ الناتج مباشرة إلى GitHub Secret. لا ترسله في المحادثة ولا تضعه في المستودع.

## 4. التحقق

بعد ضبط المفتاح العام والسرّين، يمكن تفعيل سير عمل النشر. لا تنشر إصداراً قبل
أن ينجح اختبار التوقيع والتحقق من أن المفتاح العام في التطبيق يطابق المفتاح
الخاص المخزن في GitHub Secrets.

توقيع ML-DSA-65 ما زال اختيارياً في الإعداد الحالي؛ لا تفعّل pqRequired قبل
إضافة مفتاحه العام والخاص والتحقق منهما.
