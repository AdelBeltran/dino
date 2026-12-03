<?php
declare(strict_types=1);
header('Content-Type: application/json; charset=utf-8');
echo json_encode([
    'ok' => true,
    'servicio' => 'Dino API',
    'endpoints' => [
        'POST /dino/api/registro.php' => ['nombre', 'telefono', 'correo', 'pcId', 'version'],
    ],
], JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT);
