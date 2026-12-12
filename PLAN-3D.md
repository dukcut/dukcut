# Plan para producir anuncios con gráficos animados y escenas 3D en dukcut

La [referencia de OpenAI](https://x.com/OpenAI/status/2131466959531442389) sirve para elegir pruebas visuales. Los tiempos son aproximados. Usaremos diseños propios y escenas sintéticas para probar las capacidades.

## Qué significa «nativo»

Un proyecto JSON debe poder describir la escena, animarla, previsualizar cualquier fotograma y exportarla con el mismo binario de dukcut, sin invocar un navegador, Blender ni otro motor externo. El SDK de TypeScript podrá generar ese JSON. Se admitirán recursos locales como fuentes, texturas, mallas y animaciones de esqueleto. Una biblioteca enlazada al binario es compatible con este objetivo.

Hay dos metas distintas. Para editar un anuncio con fondos filmados o ya renderizados basta llegar a la fase 2. Para calcular también el mundo 3D, sus materiales y su movimiento dentro de dukcut hacen falta las fases siguientes. Crear automáticamente un coche detallado o un personaje articulado a partir de texto queda fuera de este plan. Tampoco se presupone que la referencia se produjera con una técnica concreta.

## Hitos y dependencias

| Fase | Entrega verificable | Requiere |
|---|---|---|
| 0 | Escena de control y mediciones reproducibles | Versión actual |
| 1 | Barra de entrada y gráficos animados reutilizables | 0 |
| 2 | Cámara con perspectiva sobre capas planas | 0, con la escena de 1 para validación |
| 3 | Globo 3D con superficie y malla | 2 |
| 4 | Materiales, iluminación y efectos programables | 3 |
| 5 | Partículas, agua y movimiento procedural | 4 |
| 6 | Personajes y vehículos animados | 3, con 4 para el acabado |
| 7 | Anuncio completo y distribución multiplataforma | 5 y 6 |

La fase 6 puede avanzar en paralelo con la 5. La aceleración gráfica se evalúa desde la fase 2. La decisión de adoptarla depende de mediciones en equipos de destino.

## Fase 0 — Fijar la línea de base

- Construir un proyecto de 10 segundos a 1920 × 1080 y 24 fps con fondo generado, barra redondeada, texto con `typewriter`, icono SVG y gráfica con `trim_end`. Reutilizar composiciones y animaciones existentes.
- Registrar tiempo hasta el primer fotograma, tiempo total, memoria máxima y piezas reutilizadas en frío y en caliente. Anotar equipo, versión, codificador y número de trabajadores. Medir el compositor aparte del codificador.
- Comparar fotogramas sin comprimir obtenidos de forma aislada, por rango y en secuencia, incluidos los dos lados de un límite de pieza. Establecer presupuestos de rendimiento según estas mediciones.

**Salida.** Un ejemplo reproducible, mediciones y una lista de diferencias visuales. Cada función propuesta debe resolver una diferencia observada. Mantener los hashes existentes del compositor CPU.

## Fase 1 — Interfaces y gráficos vectoriales

**Prueba visual.** Una consulta que se escribe en pantalla (0:44) y una curva que avanza con un indicador y una cifra (0:33).

- Extender el texto animado con cursor opcional situado según los glifos visibles. Probar ligaduras, saltos de línea y escritura de derecha a izquierda.
- Compartir la evaluación de longitud de una ruta entre el trazo progresivo y la posición de un marcador. Añadir interpolación entre rutas SVG con igual estructura de segmentos. Si difieren, devolver un diagnóstico que identifique el segmento incompatible.
- Crear ejemplos del SDK para barras, ejes, etiquetas y series de datos. Mantener los componentes de interfaz como composiciones reutilizables.

**Salida.** Cambiar el texto y los datos desde el SDK sin reajustar a mano el cursor ni el marcador. Verificar inicio, mitad y final de la transformación de rutas y el error ante rutas incompatibles.

## Fase 2 — Perspectiva y cámara para capas planas

**Prueba visual.** Desplazar la cámara ante un panel de datos y un fondo situado más lejos. Mantener la barra de consulta fija en pantalla.

- Introducir un espacio de escena opcional con cámara, campo de visión, plano de recorte cercano, posición, orientación, punto de anclaje y jerarquía de transformaciones. Documentar unidades, ejes, orden de rotación y proyección.
- Usar texto, vídeo, formas y composiciones como planos con textura. Implementar recorte antes de la proyección, muestreo con corrección de perspectiva y cobertura alfa. Definir el orden de planos transparentes y documentar el límite de los planos que se cruzan hasta la fase 3.
- Mantener los elementos de pantalla fuera de la cámara. Probar si el texto conserva nitidez al acercarse y ajustar la resolución de rasterización con un límite de memoria.

**Salida.** Validar posiciones proyectadas contra puntos conocidos, paralaje, recorte al cruzar la cámara, máscaras y ausencia de halos sobre fondos claros y oscuros. El proyecto de la fase 0 debe conservar sus píxeles al omitir la cámara.

**Primer corte de producto.** Publicar aquí una versión útil para anuncios de software con material de fondo aportado por el usuario.

## Fase 3 — Geometría, profundidad y recursos 3D

**Prueba visual.** Hacer girar una esfera, revelar su retícula y acercar la cámara hasta ver el horizonte (0:11–0:22).

- Incorporar esfera, plano y caja paramétricos, mallas trianguladas, coordenadas UV, normales, texturas y dibujo de aristas. Importar primero un subconjunto documentado de GLB con recursos incrustados. Rechazar extensiones imprescindibles sin soporte.
- Implementar profundidad para superficies opacas, descarte de caras, antialiasing y una pasada separada para transparencias. Definir el tratamiento de las líneas sobre la superficie para evitar parpadeos.
- Prototipar un rasterizador CPU de referencia y medir una alternativa GPU integrada, por ejemplo con wgpu. Comparar calidad, memoria, rendimiento sin monitor y empaquetado en los tres sistemas de distribución. Elegir el backend de producción con esos resultados.

**Salida.** La esfera oculta su retícula posterior. Dos objetos que se cruzan mantienen la oclusión correcta al invertir su orden de declaración. Una textura modificada invalida las piezas afectadas, incluso dentro de una composición anidada.

## Fase 4 — Luz, materiales y efectos programables

**Prueba visual.** Iluminar el borde del planeta y pasar de una vista técnica a una superficie sombreada (0:11–0:22). Aplicar el mismo sistema a un diagrama mecánico (1:40).

- Introducir iluminación direccional y ambiental, materiales con color, rugosidad, metalicidad, normales y emisión. Añadir sombras y reflejos de entorno antes de evaluar técnicas más costosas.
- Calcular la luz en RGB lineal, conservar intensidad suficiente para el resplandor y convertir al espacio SDR del compositor al salir de la escena. Probar rampas, transparencias y zonas saturadas.
- Empezar con materiales parametrizados. Añadir un grafo de operaciones acotado para shaders personalizados con tiempo local, UV, ruido, texturas y parámetros animables. Validar tipos, ciclos y coste antes de renderizar. Reservar el código de shader libre para una decisión posterior.

**Salida.** Generar atmósfera, fresnel y una transición de material desde JSON. Comparar imágenes de referencia por backend con tolerancias explícitas. Medir el coste de cada pasada y comprobar que un grafo inválido falla durante la validación.

## Fase 5 — Partículas y entornos procedurales

**Prueba visual.** Pasar de la superficie del mar a un entorno submarino con rayos de luz y partículas (0:55–1:07).

- Añadir emisores con semilla, tasa, vida, velocidad, gravedad, color y tamaño. Derivar cada partícula de su identificador, semilla y edad para poder consultar cualquier instante.
- Crear una superficie de agua desplazada por ondas, con normales animadas, reflexión de entorno y absorción según profundidad. Combinar niebla, haces de luz y partículas. Medir el resultado antes de plantear simulación de fluidos o iluminación volumétrica completa.
- Si un efecto requiere el estado anterior, definir pasos fijos y puntos de restauración versionados. Evitar que cada trabajador tenga que simular desde el inicio del vídeo.

**Salida.** Un salto directo al segundo ocho coincide con el render secuencial del mismo backend. Cambiar la semilla modifica el efecto. Dividir el trabajo entre procesos o hilos no produce saltos en los límites de pieza.

## Fase 6 — Animación de modelos y cámara en movimiento

**Prueba visual.** Un personaje articulado que nada (1:17–1:29) y una cámara que sigue un vehículo en una curva (1:51–2:02).

- Ampliar GLB con jerarquías, pistas de animación, rotaciones por cuaterniones, esqueletos y deformación por pesos. Incorporar mezcla de acciones y deformaciones por objetivos cuando las requiera el personaje de prueba.
- Permitir trayectorias 3D, orientación hacia un objetivo y límites de giro de cámara. Animar ruedas y elementos rígidos con transformaciones locales. Muestrear cámara y geometría en los mismos instantes para el desenfoque de movimiento.
- Probar primero con una cadena articulada y un vehículo construidos con primitivas. Añadir una prueba visual con modelos propios o con licencia compatible.

**Salida.** Verificar que una articulación conserva sus uniones, que la cámara evita giros bruscos y que reproducir, invertir o recortar una acción conserva la pose esperada. Documentar qué debe contener el modelo de entrada.

## Fase 7 — Integración y lanzamiento

- Montar una pieza original de 30 segundos con interfaz, planeta, agua, personaje y vehículo. Usar el audio, los marcadores, las transiciones y las variantes de formato actuales. Probar luego una línea de tiempo de dos minutos para detectar crecimiento de memoria y costes acumulados.
- Renderizar en Linux, macOS y Windows, también en un entorno sin pantalla. Verificar exportación, previsualización, caché, cancelación y mensajes de error cuando un backend no esté disponible.
- Publicar ejemplos JSON y TypeScript, requisitos por backend, límites de complejidad y resultados de las mediciones frente a los presupuestos de la fase 0.

**Salida.** Generar el anuncio desde un proyecto limpio con el binario distribuido y sus recursos declarados. Ningún plano de prueba 3D puede depender de un vídeo de esa escena calculado de antemano.

## Límites de la comparación

Mesa usó llvmpipe. Quedan pendientes las mediciones con GPU física,
el empaquetado y la comparación en macOS y Windows. Comprobar la memoria,
la calidad y el coste por pasada con uno y varios trabajadores, también
sin monitor. El límite de error medio máximo por canal es 1.
Las pruebas actuales de OpenGL cubren geometría y profundidad.
El lector de GLB todavía rechaza objetivos de deformación y curvas cúbicas.

## Validación del anuncio

El [anuncio de 30 segundos](docs/showcase.md) y la prueba de dos minutos
ya están disponibles. Queda por reducir el tiempo de render en frío a
1080p. El tramo de prueba de 10 segundos tardó 162,06 s frente al
objetivo de 120 s. El sombreado del planeta y la superposición de escenas
a los 9 s son candidatos para medir por separado.
