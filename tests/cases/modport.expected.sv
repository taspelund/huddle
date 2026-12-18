interface bus_if (
  input logic clk
);
  logic a, b;
  modport mst (output a, input b, clk);
  modport slv (input a, output b, import task t, export f);
  modport m2 (clocking cb), m3 (.p(a[0]), input b);
  modport long_modport_name (
    input aaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbb, output ccccccccccccccc
  );
endinterface
