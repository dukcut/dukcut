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

## Contrato técnico para todas las fases

| Área | Cambio y verificación |
|---|---|
| Modelo | En `dukcut-core`, agregar campos opcionales y validar referencias, ciclos, límites y combinaciones. Mantener el tiempo en flicks y derivar las muestras del tiempo local. |
| Render | En `dukcut-render`, aislar las nuevas primitivas. En `dukcut-engine/src/compose`, integrar la escena como una fuente con imagen y cobertura. Conservar la ruta YUV actual de proyectos 2D. |
| Reutilización | En `pieces.rs`, incluir recursos transitivos, cámara, semillas, versión del renderizador y backend cuando afecten a los píxeles. Alinear `changed_frames` y `plan.rs` con esa visibilidad. Evitar invalidar el audio por cambios visuales. |
| Paralelismo | Compartir recursos de solo lectura, limitar memoria por escena y coordinar las solicitudes a la GPU entre trabajadores. Comprobar resultados con uno y varios trabajadores. |
| Compatibilidad | Actualizar esquema, tipos y pruebas del SDK, documentación y referencias de la skill en cada fase. Si cambia la CLI, actualizar también su envoltorio y sus respuestas tipadas. |
| Pruebas | Usar escenas sintéticas en integración, pruebas de píxeles del compositor y comparaciones visuales con tolerancias justificadas para GPU. Ejecutar formato, Clippy, pruebas del workspace, smoke test y pruebas del SDK. |

## Primera entrega de ingeniería

Abrir el trabajo con el ejemplo de la fase 0 y las mediciones. La primera modificación del motor será el cursor de escritura de la fase 1, con una prueba de texto proporcional. Antes de ampliar el esquema 3D, validar una cámara y dos planos con un prototipo interno. Estimar el calendario de las fases 3 a 7 después de medir ese prototipo y acordar el hardware objetivo y el nivel de realismo.

## Hito 1 — Implementación y mediciones

La [escena del SDK](sdk/typescript/examples/dashboard.ts) genera un panel de
ingresos con datos de ejemplo. La versión de control usa las funciones 2D
previas. La versión completa agrega el cursor, el marcador, la transformación
del icono y dos planos que comparten los parámetros de cámara. La barra y el
texto quedan fijos. El [manual de perspectiva](docs/animation.md#perspective-planes)
describe el sistema de coordenadas y el orden de las capas.

### Cómo repetir las mediciones en Linux

Desde la raíz del repositorio, con Bun, las dependencias de compilación y
GNU time instalados, ejecutar en un directorio temporal nuevo para separar
las dos cachés.

```bash
CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked
work=$(mktemp -d)
for scene in control planes; do
  dir="$work/$scene"
  mkdir "$dir"
  flags=()
  if [ "$scene" = control ]; then flags+=(--control); fi
  bun sdk/typescript/examples/dashboard.ts "${flags[@]}" > "$dir/project.json"
  /usr/bin/time -f '%e s %M KiB' target/debug/dukcut frame "$dir/project.json" --at 0 -o "$dir/first.png"
  for pass in cold warm; do
    /usr/bin/time -f '%e s %M KiB' target/debug/dukcut render "$dir/project.json" --workers 2 --json -o "$dir/demo.mp4" > "$dir/$pass.json"
  done
  target/debug/dukcut bench "$dir/project.json" --workers 2 --json > "$dir/bench.json"
done
```

### Registro inicial

Linux x86-64, AMD EPYC virtualizado, seis CPU disponibles, dos trabajadores,
perfil de desarrollo sin información de depuración, libx264 con el ajuste
predeterminado, 10 s a 1080p y 24 fps. Las ejecuciones coincidieron con
pruebas y compilaciones. Son observaciones de una sola pasada con carga
variable. Para evaluar una optimización se deben repetir en una máquina
libre con la misma fuente y comparar medianas.

| Medición | Control 2D | Con perspectiva |
|---|---:|---:|
| Primer fotograma, incluida la escritura del PNG | 1,35 s | 1,89 s |
| Exportación en frío, tiempo de pared | 46,33 s | 94,60 s |
| Memoria residente máxima en frío | 606 832 KiB | 574 376 KiB |
| Segunda exportación, tiempo de pared | 1,69 s | 0,66 s |
| Fotogramas reutilizados en la segunda exportación | 240/240 | 240/240 |
| Piezas reutilizadas de dos segundos | 5/5 | 5/5 |
| Composición acumulada en los trabajadores, `bench` | 125,97 s | 124,62 s |
| Codificación acumulada en los trabajadores, `bench` | 3,24 s | 2,90 s |

Los tiempos acumulados de `bench` corresponden a otra ejecución sin caché.
Como presupuesto provisional para esta escena en este entorno, investigar
si el primer PNG supera 3 s, la exportación en frío supera 120 s, la
memoria residente supera 768 MiB o la repetición vuelve a codificar algún
fotograma. No se presupone reproducción en tiempo real.

### Límites del hito

La proyección se calcula en CPU. La composición anidada se aplana antes
de proyectarse y el orden de pistas decide los solapamientos. Los cambios
de cámara se evalúan una vez por fotograma. El desenfoque de movimiento
cubre las transformaciones 2D existentes. Las rutas SVG deben compartir
comandos y subdivisiones de arco. Los modelos con volumen, las luces y el
búfer de profundidad quedan para los hitos siguientes.

## Hito 2 — Escenas y materiales nativos

Las fases 3 y 4 se pueden probar con los ejemplos de
[planeta](sdk/typescript/examples/globe.ts) y
[mecanismo](sdk/typescript/examples/mechanism.ts). La
[referencia de escenas](docs/scenes.md) documenta el formato, el subconjunto
estático de GLB, las restricciones de los grafos y la prueba de profundidad
frente a OpenGL. Los dos ejemplos se exportaron a 960 × 540 y 24 fps,
con 120 y 72 fotogramas respectivamente.

### Coste de composición

Desde la raíz, con Bun y el binario compilado, ejecutar
`python3 scripts/scene-cost.py target/debug/dukcut`. La prueba usa doce
fotogramas del planeta entre 2 y 2,5 s a 320 × 180, sin caché, con un
trabajador y un hilo de Rayon. Se alterna el orden de las variantes.
Medianas de cinco ejecuciones en Linux x86-64 con el perfil de desarrollo
mientras se ejecutaban otras pruebas.

| Funciones activadas de forma acumulativa | ms por fotograma |
|---|---:|
| Geometría y retícula | 39,17 |
| Más iluminación | 44,58 |
| Más grafo de material | 100,75 |
| Más sombras | 154,92 |
| Más resplandor | 180,75 |

Las diferencias aproximan el coste de activar cada función en esta escena.
La carga concurrente puede alterar las diferencias entre filas. El grafo
y las sombras son candidatos para repetir la medición en modo release
con la máquina libre.

### Límites de la comparación

Se mantiene el renderizado en CPU. La prueba de triángulos con OpenGL
sin pantalla dio 0,12 niveles de error medio máximo por canal frente al
límite de 1. Mesa usó llvmpipe en esta máquina. Quedan pendientes las
mediciones con GPU física, el empaquetado y la comparación en macOS y
Windows. La prueba de OpenGL cubre geometría y profundidad. Los materiales
y el resplandor se verifican con pruebas de píxeles en CPU.

## Hito 3 — Entornos y animación

### Fase 5

El [ejemplo de inmersión](sdk/typescript/examples/dive.ts) cruza el
agua con la cámara y muestra 1.450 partículas. En Linux x86-64 sin
pantalla, perfil de desarrollo, dos trabajadores y tres hilos de Rayon,
exportar 216 fotogramas a 640 × 360, 24 fps, x264 CRF 16 sin caché tardó
50,09 s de pared y usó 137.684 KiB de memoria residente máxima. Había
compilaciones simultáneas. La prueba de integración compara la luminancia
decodificada con uno y dos trabajadores y el rango a partir del segundo
ocho. También compara el RGB de una consulta directa con la misma fase
del reloj y otra semilla. Las ondas analíticas, los haces en pantalla y
la trayectoria balística evitan guardar estados de simulación.

### Fase 6

El [pez articulado](sdk/typescript/examples/swimmer.ts) genera un GLB
propio con una malla, dos articulaciones y dos acciones que se mezclan.
El [vehículo](sdk/typescript/examples/drive.ts) sigue un arco con las
ruedas en coordenadas locales. La cámara se desplaza y apunta al vehículo.
La [referencia](docs/scenes.md#actions-parents-and-camera-tracking) incluye
los comandos y los límites de importación.

En el mismo entorno de desarrollo se exportaron 96 fotogramas del pez en
6,47 s y 72 del vehículo en 32,78 s, a 640 × 360, 24 fps, x264 CRF 16,
con dos trabajadores y sin reutilizar fotogramas. El vehículo usa sombras.
Las mediciones corresponden a una ejecución por escena sin desenfoque.

La prueba de esqueleto verifica el pivote y la interpolación de cuaterniones.
Las pruebas de integración comparan poses al invertir, repetir, mezclar y
recortar, mantienen un objeto hijo centrado durante el giro y verifican
el cambio de caché al activar cuatro muestras de obturador. La orientación
limita el ángulo por eje. La suavidad depende de la trayectoria animada.
El pez se deforma con pesos de esqueleto. No requiere objetivos de
deformación y el lector todavía rechaza esos objetivos y las curvas cúbicas.

## Hito 4 — Anuncio integrado y comprobación de paquetes

[¿Hasta dónde llega una idea?](examples/showcase/project.json) dura 30 s
a 24 fps. La pregunta animada da paso a la órbita, la inmersión, el pez
articulado y el vehículo. El nombre de dukcut aparece al final. Hay seis
capítulos, dos fundidos entre escenas y un barrido. El
[generador](sdk/typescript/examples/showcase.ts) prepara el JSON, el GLB
y la música original. El [manual](docs/showcase.md) incluye los comandos,
las dependencias y los límites. Las variantes cambian la cámara y el
encuadre del pez. La vertical también amplía el campo de visión del planeta
y lo anima durante la curva del vehículo.

### Mediciones en Linux x86-64 sin pantalla

Binario del paquete de distribución, libx264, CRF 16, dos trabajadores,
tres hilos de Rayon, proyectos sin piezas previas. Las exportaciones
coincidieron con otras mediciones. Son observaciones individuales.

| Entrega a 24 fps | Fotogramas | Tiempo del motor |
|---|---:|---:|
| Horizontal 960 × 540 | 720 | 93,11 s |
| Cuadrada 540 × 540 | 720 | 95,40 s |
| Vertical 540 × 960 | 720 | 88,38 s |

En la horizontal, GNU time registró 93,23 s y 266.984 KiB de RSS máxima
en frío. Al repetirla, 0,33 s y 51.628 KiB. Se reutilizaron las 23 piezas
y el audio. La comprobación del proyecto no encontró incidencias. Midió
−19,9 LUFS y un pico de −10,0 dB.

### Prueba de dos minutos

Al repetir cuatro veces el anuncio, el motor reconoce las piezas iguales
incluso con la caché persistente desactivada. El proyecto de prueba añade
un indicador continuo. El plan confirmó 92 piezas y 2.880 fotogramas por
codificar. En el perfil de desarrollo a escala 0,25 (240 × 136), la
exportación tardó 95,56 s. Los máximos de RSS muestreados en grupos de
720 fotogramas fueron 96.992, 103.108, 103.216 y 104.972 KiB. El aumento
entre extremos fue de 7,8 MiB. Una prueba de dos minutos a esa escala
no permite descartar fugas a largo plazo o a resoluciones mayores.

### Comparación con los presupuestos de la fase 0

Para repetir la prueba, generar el anuncio en un directorio nuevo, cambiar
`output.width` y `output.height` a 1920 y 1080 sin usar una variante,
fijar `RAYON_NUM_THREADS=3` y medir con GNU time un PNG a 0 s y dos
exportaciones con `render project.json --range 0:10 --workers 2 --json
--progress -o budget.mp4`. Se usó el ajuste predeterminado de x264.
El tramo abarca la interfaz, el planeta y el comienzo de la inmersión.

| Medición | Presupuesto inicial | Con otros renders | Sin otros renders |
|---|---:|---:|---:|
| Primer PNG | 3 s | 0,37 s | 0,28 s |
| 240 fotogramas en frío | 120 s | 178,37 s | 162,06 s |
| RSS máxima en frío | 768 MiB | 688,2 MiB | 693,8 MiB |
| Fotogramas reutilizados | 240 | 240 | 240 |
| Segunda exportación | — | 0,30 s | 0,29 s |

El tiempo en frío superó el presupuesto en 42,06 s aun sin otros renders.
El primer PNG, la memoria y la reutilización quedaron dentro del objetivo.
El presupuesto se fijó para un panel 2D en desarrollo. Aquí se usó el
paquete de distribución y otro contenido, por lo que esta comparación no
mide una regresión del panel. Para investigar el coste conviene aislar
el sombreado del planeta y la superposición de escenas a los 9 s.
