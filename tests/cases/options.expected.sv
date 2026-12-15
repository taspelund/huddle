module opts #(parameter W = 8) (input logic [W - 1:0] a, output logic y);
    logic [W - 1:0] x;
    logic z;
    assign y = ^a[W - 1:1];
    sub u_sub (.a(a), .y(y));
endmodule
