import type { Lang } from "./i18n";

export function termsText(lang: Lang) {
  if (lang === "en") {
    return [
      "These terms govern the use of this software developed by SoftwCloud (softwcloud.com).",
      "1. License. You receive the source code so you can use it, study it, modify it, and share your changes. This is a license, not a sale. Moral rights stay with the author.",
      "2. Credit. If you share it, you must say that the original is from SoftwCloud and that your copy is modified. You may not present the original as if you had created it, and you may not use the SoftwCloud name or marks on another product.",
      "3. Third parties. Keys and third-party services, such as Gemini or ChatGPT, are not part of this license.",
      "4. As is. The program is delivered as it is. There is no promise that it will fit a particular purpose, that it has no faults, or that support will be provided. Article 1604 of the Civil Code allows that agreement.",
      "5. Your responsibility. Whoever uses it answers for the use, for what they ask the artificial intelligence, for the result, and for their own changes or someone else’s. SoftwCloud does not answer for damage, loss of data, decisions, content, interruptions, or harm that comes from using it, from being unable to use it, or from a modified version.",
      "6. What this waiver does not cover. The waiver does not cover willful misconduct or gross negligence (articles 1522 and 63 of the Civil Code), nor harm to life or health. If there is a consumer relationship, Law 1480 of 2011 may set aside a clause that removes duties the law does not allow to be removed. This is not a total waiver: the law does not allow that part.",
      "7. Data and the law. Whoever uses it looks after the personal data the program stores on the computer (Law 1581 of 2012) and may not use it to commit a crime.",
      "8. Acceptance. Accepting means you read this. If you do not agree, do not use it.",
    ].join("\n\n");
  }
  if (lang === "hi") {
    return [
      "ये शर्तें SoftwCloud (softwcloud.com) द्वारा विकसित इस सॉफ़्टवेयर के उपयोग पर लागू होती हैं।",
      "1. लाइसेंस। आपको स्रोत कोड इसलिए मिलता है कि आप उसे इस्तेमाल कर सकें, पढ़ सकें, बदल सकें और अपने बदलाव बाँट सकें। यह लाइसेंस है, बिक्री नहीं। नैतिक अधिकार लेखक के पास रहते हैं।",
      "2. श्रेय। बाँटते समय बताना होगा कि मूल SoftwCloud का है और आपकी प्रति बदली हुई है। मूल को ऐसा नहीं दिखा सकते जैसे आपने बनाया हो, और SoftwCloud का नाम या चिह्न किसी दूसरे उत्पाद पर नहीं लगा सकते।",
      "3. तीसरे पक्ष। चाबियाँ और तीसरे पक्ष की सेवाएँ, जैसे Gemini या ChatGPT, इस लाइसेंस में नहीं आतीं।",
      "4. जैसा है। कार्यक्रम जैसा है वैसा दिया जाता है। यह वादा नहीं है कि वह किसी खास काम आएगा, उसमें गलती नहीं होगी, या सहायता मिलेगी। नागरिक संहिता का अनुच्छेद 1604 यह समझौता करने देता है।",
      "5. आपकी ज़िम्मेदारी। जो इसे इस्तेमाल करता है, वह उपयोग का, कृत्रिम बुद्धिमत्ता से जो माँगता है उसका, परिणाम का, और अपने या किसी और के बदलावों का ज़िम्मेदार है। SoftwCloud नुकसान, डेटा की हानि, फैसलों, सामग्री, रुकावट या उस हानि का ज़िम्मेदार नहीं है जो इसे इस्तेमाल करने, इस्तेमाल न कर पाने, या बदली हुई प्रति से आए।",
      "6. यह छूट क्या नहीं ढकती। यह छूट जानबूझकर की गई हानि या भारी लापरवाही को नहीं ढकती (नागरिक संहिता के अनुच्छेद 1522 और 63), न जीवन या स्वास्थ्य की हानि को। यदि उपभोक्ता संबंध हो, तो Law 1480 of 2011 ऐसी शर्त को हटा सकती है जो कानून द्वारा न हटने वाले कर्तव्य हटा दे। पूरी छूट का वादा नहीं है: कानून वह हिस्सा नहीं छोड़ता।",
      "7. डेटा और कानून। जो इसे इस्तेमाल करता है, वह उस व्यक्तिगत डेटा की देखभाल करता है जो कार्यक्रम कंप्यूटर पर रखता है (Law 1581 of 2012), और इसे अपराध के लिए इस्तेमाल नहीं कर सकता।",
      "8. स्वीकृति। स्वीकार करने का अर्थ है कि आपने इसे पढ़ लिया। यदि सहमत नहीं हैं, तो इसका उपयोग न करें।",
    ].join("\n\n");
  }
  return [
    "Estos términos regulan el uso de este software desarrollado por SoftwCloud (softwcloud.com).",
    "1. Licencia. Recibes el código fuente para usarlo, estudiarlo, modificarlo y compartir los cambios. Es una licencia, no una venta. Los derechos morales se quedan con el autor.",
    "2. Crédito. Si lo compartes, debes decir que el original es de SoftwCloud y que tu copia está modificada. No puedes presentar el original como si lo hubieras creado tú, ni usar el nombre o las marcas de SoftwCloud en otro producto.",
    "3. Terceros. Las claves y los servicios de terceros, como Gemini o ChatGPT, no entran en la licencia.",
    "4. Tal cual. El programa se entrega tal cual. No hay promesa de que sirva para un fin concreto, de que no tenga fallos ni de que haya soporte. El artículo 1604 del Código Civil permite pactar eso.",
    "5. Tu responsabilidad. Quien lo usa responde por el uso, por lo que le pide a la inteligencia artificial, por el resultado y por los cambios propios o de otra persona. SoftwCloud no responde por daños, pérdida de datos, decisiones, contenidos, interrupciones ni perjuicios que vengan de usarlo, de no poder usarlo o de una versión modificada.",
    "6. Lo que esta exención no cubre. La exención no cubre el dolo ni la culpa grave (artículos 1522 y 63 del Código Civil), ni daños a la vida o a la salud. Si hay relación de consumo, la Ley 1480 de 2011 puede dejar sin efecto una cláusula que quite deberes que la ley no permite quitar. No es una exención total: esa parte la ley no la deja.",
    "7. Datos y la ley. Quien lo usa cuida los datos personales que el programa guarde en el equipo (Ley 1581 de 2012) y no puede usarlo para cometer un delito.",
    "8. Aceptación. Aceptar significa que lo leíste. Si no estás de acuerdo, no lo uses.",
  ].join("\n\n");
}
